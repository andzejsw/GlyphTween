"""Package and exercise the just-built MCP executable. Only CI needs Python."""
from hashlib import sha256
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


def output(*args):
    return subprocess.check_output(args, encoding="utf-8").strip()


def notices(packages):
    # These two registry archives omit their upstream MIT text. Their sibling
    # crates ship byte-identical copies, checked against the upstream revisions.
    copies = {
        # iKeySort 688424e09b7758d04e62e350160d164c7384f54b / LICENSE
        ("i_key_sort", "0.12.0"): ("i_tree", "47e00f18b265d350a2860d3899f17dd1c7689b966545e929df8ffa7033f5acdc"),
        # iOverlay 84c5fb14931eebbdcf52175daa81b206fadbdfce / LICENSE-MIT
        ("i_overlay", "9.5.0"): ("i_float", "260cc580f53a756821a0f35475e2cd6da790f8fed0efc058252fe1bed8f2689e"),
    }
    roots = {p["name"]: Path(p["manifest_path"]).parent for p in packages}
    sections = ["Third-party notices for GlyphTween and its build dependencies"]
    for p in sorted(packages, key=lambda item: (item["name"], item["version"])):
        if p["source"] is None:
            continue
        name, version = p["name"], p["version"]
        root = Path(p["manifest_path"]).parent
        files = {f.name.lower(): f for f in root.iterdir() if f.is_file()}
        if (name, version) in copies:
            other, digest = copies[name, version]
            license_file = roots[other] / "LICENSE"
            if sha256(license_file.read_bytes()).hexdigest() != digest:
                raise ValueError(f"License text changed for {name}")
        else:
            candidates = ("license-mit", "license-mit.md", "license", "license.md", "license.txt")
            license_file = next((files[k] for k in candidates if k in files), None)
            if not license_file:
                raise ValueError(f"Review license for {name} {version}")
        sections.extend([f"=== {name} {version} ===", license_file.read_text(encoding="utf-8").strip()])
        for extra in ("copyright", "notice", "license-unicode"):
            if extra in files:
                sections.append(files[extra].read_text(encoding="utf-8").strip())
    return "\n\n".join(sections) + "\n"


def agent_guide(exe, windows):
    sections = [
        "# GlyphTween for coding agents",
        "Use the connected GlyphTween tool when available. Otherwise run the bundled "
        + ("`./glyphtween.exe`" if windows else "`./glyphtween`")
        + " from this folder or its absolute path.",
        output(exe, "spec"),
        "## Reuse one MCP session",
        output(exe, "spec", "short", "session", "assets"),
        "## Independent CLI requests",
        output(exe, "spec", "batch"),
    ]
    if windows:
        sections.extend([
            "## Windows file inputs",
            "For Node.js use the launcher below. Substitute the absolute executable path if needed.",
            output(exe, "spec", "windows"),
        ])
    return "\n\n".join(sections) + "\n"


def verify(folder, name, version):
    exe = (folder / name).resolve()
    if sha256(exe.read_bytes()).hexdigest() != (folder / "SHA256SUMS").read_text().split()[0]:
        raise ValueError("Executable checksum mismatch")
    caps = json.loads(output(exe, "capabilities"))
    if caps["package_version"] != version or caps["mcp"] is not True:
        raise ValueError("Expected the MCP build for the current package version")
    guide = (folder / "AGENTS.md").read_text(encoding="utf-8")
    if guide != agent_guide(exe, name.endswith(".exe")):
        raise ValueError("Packaged agent guide does not match the extracted binary")
    example = Path("docs/morph.json")
    request = json.loads(example.read_bytes())
    messages = [
        {"id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "release-check", "version": version}}},
        {"method": "notifications/initialized"},
        {"id": 2, "method": "tools/list", "params": {}},
        {"id": 3, "method": "tools/call", "params": {"name": "glyphtween", "arguments": request}},
    ]
    expected = json.loads(output(exe, "run", example))
    for flags in ([], ["--compact"]):
        if flags:
            request["pair"] = [request.pop(k) for k in ("from", "to", "duration_ms", "easing")]
        lines = "".join(json.dumps({"jsonrpc": "2.0", **msg}) + "\n" for msg in messages)
        replies = subprocess.check_output([exe, "mcp", *flags], input=lines.encode(), timeout=20)
        init, listing, call = [json.loads(line)["result"] for line in replies.splitlines()]
        tool = listing["tools"][0]
        result = json.loads(call["content"][0]["text"])
        if (init["serverInfo"]["version"] != version or tool["name"] != "glyphtween"
                or ("pair" in tool["inputSchema"].get("properties", {})) != bool(flags)
                or call["isError"] or not result["ok"] or result != expected):
            raise ValueError(f"Packaged MCP morph {flags} did not match the CLI")
    adapter = Path("src/api/android-client.mjs").read_text(encoding="utf-8")
    if output(exe, "spec", "android-client").strip() != adapter.strip():
        raise ValueError("Packaged Android adapter differs from source")
    print(f"Verified CLI, plain and compact MCP morph on {name} {version}")


def package(host, destination):
    platforms = {
        "x86_64-pc-windows-msvc": ("windows-x86_64", "glyphtween.exe", "zip"),
        "x86_64-unknown-linux-gnu": ("linux-x86_64", "glyphtween", "gztar"),
        "aarch64-apple-darwin": ("macos-arm64", "glyphtween", "gztar"),
    }
    platform, name, kind = platforms[host]
    meta = json.loads(output("cargo", "metadata", "--locked", "--format-version", "1",
                             "--features", "mcp", "--filter-platform", host))
    version = next(p["version"] for p in meta["packages"] if p["id"] == meta["resolve"]["root"])
    stem = f"glyphtween-v{version}-{platform}"
    destination.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as root:
        folder = Path(root) / stem
        folder.mkdir()
        for src in [Path(meta["target_directory"]) / "release" / name, "LICENSE"]:
            shutil.copy2(src, folder)
        guide = agent_guide(folder / name, platform == "windows-x86_64")
        (folder / "AGENTS.md").write_text(guide, encoding="utf-8")
        (folder / "THIRD_PARTY_LICENSES.txt").write_text(notices(meta["packages"]), encoding="utf-8")
        std = Path(output("rustc", "--print", "sysroot")) / "share/doc/rust/COPYRIGHT-library.html"
        shutil.copy2(std, folder)
        digest = sha256((folder / name).read_bytes()).hexdigest()
        (folder / "SHA256SUMS").write_bytes(f"{digest}  {name}\n".encode())
        archive = shutil.make_archive(str(destination / stem), kind, root, stem)
    extracted = destination / "unpacked"
    extracted.mkdir()
    shutil.unpack_archive(archive, extracted)
    expected = {name, "LICENSE", "SHA256SUMS", "THIRD_PARTY_LICENSES.txt", "AGENTS.md", std.name}
    if {p.name for p in (extracted / stem).iterdir()} != expected:
        raise ValueError("Unexpected archive contents")
    verify(extracted / stem, name, version)
    print(f"Verified {Path(archive).name}")


if __name__ == "__main__":
    package(sys.argv[1], Path(sys.argv[2]))
