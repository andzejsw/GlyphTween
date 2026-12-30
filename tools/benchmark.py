"""Compare two local CLI releases. Requires only the Python standard library.

From the repo root, run python tools/benchmark.py OLD_BINARY NEW_BINARY [ROUNDS].
Append --allow-fade-history only when crossing the 0.14 project format change.
Both binaries must support the v1.5 batch contract. Startup and transport are
included, and each batch uses one worker. Compare only like-for-like builds.
"""
import json
import statistics
import subprocess
import sys
import time
from pathlib import Path


def icon(name):
    return Path('examples', name + '.svg').read_text(encoding='utf-8')


def run(binary, request):
    return subprocess.check_output([binary, 'batch', '-', '--jobs', '1'], input=request)


def compare(old, new, rounds, allow_fade_history=False):
    if rounds < 2 or rounds % 2:
        raise SystemExit('Use an even number of rounds, at least two.')
    sun, moon, play, pause = map(icon, ('sun', 'moon', 'play-unsplit', 'pause'))
    project = json.loads(Path('docs/checkmark.json').read_text(encoding='utf-8'))
    cases = [
        ('align', 256, {'command':'fix', 'from': play, 'to':pause}),
        ('sequence', 160, {'command':'animate','auto':True,'keyframes':[sun,moon,sun]}),
        ('validate', 24, {'command':'morph','from':sun,'to':moon,'frames':13,'size':128}),
        ('export', 128, {'command':'export','project':project,'format':'svg-frames','frames':32}),
        ('preview', 10, {'command':'preview','project':project,'frames':9,'columns':3,'size':128}),
    ]
    for name, count, operation in cases:
        req = json.dumps([operation]*count).encode()
        expected = run(old, req)
        actual = run(new, req)
        note = 'identical'
        if allow_fade_history and name == 'sequence':
            field = b'"generated_fades":true,'
            if actual.count(field) != count or actual.replace(field, b'') != expected:
                raise SystemExit('Expected only generated_fades=true on every sequence')
            note = 'only generated_fades=true added'
        elif expected != actual:
            raise SystemExit(f'{name} output differs between releases')
        timings = [[], []]
        for i in range(rounds):
            for j in (i%2, 1-i%2):
                start = time.perf_counter()
                response = run((old, new)[j], req)
                timings[j].append(1000*(time.perf_counter()-start))
                if response != (expected, actual)[j]:
                    raise SystemExit(f'{name} output changed during timing')
        before, after = map(statistics.median, timings)
        print(f'{name:10} {before:.1f} -> {after:.1f} ms ({100*(after/before-1):+.1f}%), {note}',flush=True)


if __name__ == '__main__':
    allow_fade_history = sys.argv[-1] == '--allow-fade-history'
    if allow_fade_history:
        sys.argv.pop()
    if len(sys.argv) not in (3, 4):
        raise SystemExit(__doc__)
    compare(sys.argv[1], sys.argv[2], int(sys.argv[3]) if len(sys.argv) == 4 else 16,
            allow_fade_history)
