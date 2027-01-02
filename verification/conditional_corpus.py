#!/usr/bin/env python3
"""Bounded scalar conditional observations. Self-test is NOT guest certification."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile


def corpus():
    cases = []
    def add(name, body, kind, value=None):
        cases.append(dict(id=name, source='pub fnc main(): int { '+body+' }',
                          expected=dict(kind=kind, value=value)))
    for flag in ('true', 'false'):
        for name, good, bad, kind in [('zero', '42', 'Integer.div_trunc(1,0)', 'division_by_zero'),
                                      ('overflow', '42', '9223372036854775807+1', 'overflow')]:
            y, n = (good, bad) if flag == 'true' else (bad, good)
            add(f'{flag}-{name}-skip', f'return if {flag} then {y} else {n} fi;', 'value', 42)
            add(f'{flag}-{name}-selected', f'return if {flag} then {n} else {y} fi;', kind)
    add('predicate-zero', 'return if Integer.div_trunc(1,0) eq 0 then 42 else 0 fi;', 'division_by_zero')
    add('predicate-overflow', 'return if 9223372036854775807+1 eq 0 then 42 else 0 fi;', 'overflow')
    add('nested', 'return if (if true then 2 else Integer.div_trunc(1,0) fi) eq 2 then 42 else 0 fi;', 'value', 42)
    add('reused-local', 'val x=if false then Integer.div_trunc(1,0) else 21 fi; return x+x;', 'value', 42)
    add('eager-local', 'val x=Integer.div_trunc(1,0); return if true then 42 else 0 fi;', 'division_by_zero')
    add('eager-local-overflow', 'val x=9223372036854775807+1; return if true then 42 else Integer.div_trunc(1,0) fi;', 'overflow')
    add('arithmetic-join', 'return 2+(if true then 40 else Integer.div_trunc(1,0) fi);', 'value', 42)
    add('negative-value', 'return if false then Integer.div_trunc(1,0) else -42 fi;', 'value', -42)
    add('unless', 'return unless false then 42 else Integer.div_trunc(1,0) fi;', 'value', 42)
    add('ifnot', 'return ifnot true then Integer.div_trunc(1,0) else 42 fi;', 'value', 42)
    for name, body, code in [
        ('missing-else', 'return if true then 42 fi;', 'E_SYNTAX'),
        ('int-predicate', 'return if 1 then 42 else 0 fi;', 'E_SYNTAX'),
        ('bool-arm', 'return if true then 42 else false fi;', 'E_SYNTAX'),
        ('unknown-dead-arm', 'return if true then 42 else unknown fi;', 'E_UNKNOWN_NAME'),
    ]:
        add(name, body, 'reject', code)
    return cases


def observation(status, stdout, stderr):
    if stderr:
        raise ValueError('unexpected guest stderr')
    if status == 0 and len(stdout) == 8:
        return dict(kind='value', value=int.from_bytes(stdout, 'little', signed=True))
    if status in (70, 71) and not stdout:
        return dict(kind={70:'overflow', 71:'division_by_zero'}[status], value=None)
    raise ValueError('invalid native result envelope')


def rejection(status, stdout, stderr, artifact_exists):
    if status != 2 or stdout or artifact_exists:
        raise ValueError('invalid compile rejection envelope')
    lines = stderr.decode('ascii').splitlines()
    if len(lines) != 1 or not lines[0].startswith('E_'):
        raise ValueError('invalid compile diagnostic')
    return dict(kind='reject', value=lines[0])


def run(compiler, case, optimized):
    with tempfile.TemporaryDirectory(prefix='atto-cfg-') as directory:
        source, artifact = (Path(directory)/name for name in ('case.atto','guest'))
        source.write_text(case['source'], encoding='ascii')
        args = [compiler, 'compile'] + (['--optimize'] if optimized else []) + [str(source), '-o', str(artifact)]
        p = subprocess.run(args, capture_output=True, timeout=15, check=False)
        if case['expected']['kind'] == 'reject':
            return rejection(p.returncode, p.stdout, p.stderr, os.path.lexists(artifact))
        if p.returncode != 0 or p.stdout or p.stderr or not artifact.is_file() or artifact.is_symlink():
            raise ValueError('compiler failed to produce a regular artifact')
        q = subprocess.run([str(artifact)], capture_output=True, timeout=5, check=False)
        return observation(q.returncode, q.stdout, q.stderr)


def self_test():
    good = 0
    for n in (-(1<<63), -42, 0, 42, (1<<63)-1):
        assert observation(0, n.to_bytes(8, 'little', signed=True), b'') == dict(kind='value', value=n)
        good += 1
    for status, kind in ((70,'overflow'),(71,'division_by_zero')):
        assert observation(status,b'',b'') == dict(kind=kind,value=None)
        good += 1
    assert rejection(2,b'',b'E_SYNTAX\n',False) == dict(kind='reject',value='E_SYNTAX')
    good += 1
    invalid = [(observation, (0,b'',b'')), (observation,(0,b'0'*9,b'')),
               (observation,(70,b'0',b'')), (observation,(71,b'',b'error')),
               (observation,(-11,b'',b'')), (observation,(74,b'',b'')),
               (rejection,(0,b'',b'E_SYNTAX\n',False)),
               (rejection,(2,b'',b'E_SYNTAX\n',True)),
               (rejection,(2,b'x',b'E_SYNTAX\n',False)),
               (rejection,(2,b'',b'E_SYNTAX\nE_LIMIT\n',False)),
               (rejection,(2,b'',b'',False))]
    for fn,args in invalid:
        try: fn(*args)
        except ValueError: continue
        raise AssertionError('accepted invalid envelope')
    print(json.dumps(dict(status='HOST_SELF_TEST_ONLY', positive=good, negative=len(invalid), guest_runs=0)))


def main():
    p = argparse.ArgumentParser()
    mode = p.add_mutually_exclusive_group(required=True)
    mode.add_argument('--self-test', action='store_true')
    mode.add_argument('--list', action='store_true')
    mode.add_argument('--compiler')
    args = p.parse_args()
    if args.self_test:
        self_test(); return
    cases = corpus()
    if args.list:
        print(json.dumps(cases, indent=2)); return
    compiler = str(Path(args.compiler).resolve(strict=True))
    for case in cases:
        for optimized in (False,True):
            actual = run(compiler,case,optimized)
            if actual != case['expected']:
                raise AssertionError((case['id'],optimized,case['expected'],actual))
            print(json.dumps(dict(id=case['id'], optimized=optimized,
                source_sha256=hashlib.sha256(case['source'].encode('ascii')).hexdigest(), observation=actual)))
    print(json.dumps(dict(status='CANDIDATE_CASES_MATCH', cases=len(cases), modes=2)))


if __name__ == '__main__':
    main()
