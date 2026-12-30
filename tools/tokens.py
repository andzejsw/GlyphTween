"""Compare actual stdio workflows. --bytes needs only Python, token mode needs tiktoken."""
import argparse
import base64
import json
from pathlib import Path
import subprocess


def compact(data):
    return json.dumps(data, ensure_ascii=False, separators=(",", ":"))


def check(ok, message):
    if not ok:
        raise SystemExit(message)


class MCP:
    def __init__(self, process, count):
        self.p = process
        self.count = count
        self.i = 0
        self.cost = 0
        self.req("initialize", dict(protocolVersion="2025-11-25", capabilities={},
                                   clientInfo={"name": "glyphtween-tokens", "version": "1"}))
        self.req("notifications/initialized", {}, notify=True)

    def req(self, method, params, notify=False):
        msg = dict(jsonrpc="2.0", method=method, params=params)
        if not notify:
            self.i += 1
            msg["id"] = self.i
        self.p.stdin.write((compact(msg) + "\n").encode())
        self.p.stdin.flush()
        if not notify:
            response = json.loads(self.p.stdout.readline())
            check(response["id"] == self.i and "result" in response, "Invalid JSON-RPC reply")
            return response["result"]

    def call(self, command, **args):
        request = dict(command=command, **args)
        result = self.req("tools/call", dict(name="glyphtween", arguments=request))
        blocks = result["content"]
        check(not result["isError"], blocks[0]["text"][:256])
        # Include every text block, even base64 embedded in JSON. Images have a separate cost.
        self.cost += self.count(compact(request))
        self.cost += sum(self.count(b["text"]) for b in blocks if b["type"] == "text")
        text = json.loads(blocks[0]["text"])
        check(text["ok"], "Operation failed")
        if args.get("image"):
            check(len(blocks) == 2 and blocks[1]["type"] == "image"
                  and blocks[1]["mimeType"] == "image/png" and "png_base64" not in text,
                  "Expected a native image with no duplicate text")
            text["png_base64"] = blocks[1]["data"]
        return text


def run_flow(server, project, ops, use_refs):
    server.cost = 0
    args = dict(project=project)
    if use_refs:
        info = server.call("describe", **args, remember=True)
        args = dict(project_id=info["project_id"], revision=info["revision"])
        edit = server.call("timeline", **args, ops=ops)
        args["revision"] = edit["revision"]
    else:
        server.call("describe", **args)
        edit = server.call("timeline", **args, ops=ops, fields=["project", "edits", "tracks", "changes"])
        args = dict(project=edit["project"])
    report = server.call("validate", **args, frames=61, size=160, key_aware=True)
    target = dict(format="svg", strict_fidelity=True)
    preflight = server.call("preflight", **args, **target)
    check(report["valid"] and preflight["compatible"], "Quality check failed")
    preview = server.call("preview", **args, frames=9, columns=9, size=96,
                          **({"image": True} if use_refs else {}))
    svg = server.call("export", **args, **target)["svg"]
    png = base64.b64decode(preview["png_base64"], validate=True)
    check(png.startswith(b"\x89PNG\r\n\x1a\n") and "<svg" in svg, "Missing artwork")
    return edit["changes"], report, preflight, png, svg


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--bytes", action="store_true")
    args = parser.parse_args()
    if args.bytes:
        def count(s):
            return len(s.encode())
    else:
        import tiktoken
        encoding = tiktoken.get_encoding("o200k_base")

        def count(s):
            return len(encoding.encode_ordinary(s))

    def load(name):
        return json.loads((Path(__file__).resolve().parents[1] / "docs" / (name + ".json")).read_bytes())

    jobs = {"two-tracks": load("retime"), "orbit": [{"op": "scale_time", "factor": 1.25}]}
    baseline = {}
    report = {"unit": "bytes" if args.bytes else "o200k_base"}
    for mode in ("regular", "compact"):
        short = mode == "compact"
        cmd = [args.binary.resolve(), "mcp"] + (["--compact"] if short else [])
        results = report[mode] = {}
        with subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
            server = MCP(proc, count)
            results["listing"] = count(compact(server.req("tools/list", {})))
            guide = server.call("spec", topic="timeline scale_time")
            check("factor" in guide["text"], "Missing scale_time instructions")
            results["lookup"] = server.cost
            for name, ops in jobs.items():
                artifacts = run_flow(server, load(name), ops, short)
                if short:
                    check(artifacts == baseline[name], f"Results changed for {name}")
                else:
                    baseline[name] = artifacts
                results[name] = server.cost
        check(proc.returncode == 0, "MCP failed")
    print(json.dumps(report, sort_keys=True))
    limits = {"listing": 3200 if args.bytes else 900, "lookup": 800 if args.bytes else 200}
    for item, limit in limits.items():
        check(report["compact"][item] <= limit, f"Compact {item} regression")
    for name in jobs:
        check(report["compact"][name] * 4 <= report["regular"][name], f"Text regression for {name}")


if __name__ == "__main__":
    main()
