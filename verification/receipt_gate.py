#!/usr/bin/env python3
"""Check Rust conditional-corpus receipt contents, not runner authenticity."""
import argparse
import hashlib
import json
from pathlib import Path

LIMIT = 262144


def unique(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError('duplicate key')
        result[key] = value
    return result


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(',', ':'), allow_nan=False)


def validate(raw, cases):
    if not raw or len(raw) > LIMIT or not raw.endswith(b'\n'):
        raise ValueError('invalid receipt size or termination')
    rows = [json.loads(line, object_pairs_hook=unique) for line in raw.decode('utf-8').split('\n')[:-1]]
    if not cases or len(rows) != 2 * len(cases) + 1:
        raise ValueError('incomplete receipt')
    expected = {}
    for case in cases:
        for mode in (False, True):
            key = (case['id'], mode)
            if key in expected:
                raise ValueError('duplicate fixture identity')
            expected[key] = dict(id=case['id'], optimized=mode,
                source_sha256=hashlib.sha256(case['source'].encode('ascii')).hexdigest(),
                observation=case['expected'])
    for row in rows[:-1]:
        if not isinstance(row, dict) or type(row.get('id')) is not str or type(row.get('optimized')) is not bool:
            raise ValueError('invalid receipt identity')
        key = (row['id'], row['optimized'])
        if key not in expected or canonical(row) != canonical(expected.pop(key)):
            raise ValueError('unexpected or duplicate receipt observation')
    summary = dict(status='CANDIDATE_CASES_MATCH', cases=len(cases), modes=2)
    if expected or canonical(rows[-1]) != canonical(summary):
        raise ValueError('invalid receipt summary')
    return len(rows)-1


def self_test():
    from copy import deepcopy
    cases = [dict(id='value', source='example A', expected=dict(kind='value', value=1)),
             dict(id='fault', source='example B', expected=dict(kind='division_by_zero', value=None))]
    rows = [dict(id=c['id'], optimized=m,
                 source_sha256=hashlib.sha256(c['source'].encode('ascii')).hexdigest(),
                 observation=c['expected']) for c in cases for m in (False, True)]
    rows.append(dict(status='CANDIDATE_CASES_MATCH', cases=2, modes=2))
    def encode(rs):
        return ('\n'.join(json.dumps(r) for r in rs)+'\n').encode()
    raw = encode(rows)
    assert validate(raw, cases) == 4
    assert validate(encode(rows[1:4]+rows[:1]+rows[-1:]), cases) == 4
    invalid = [b'', raw[:-1], raw+b'\n', b' '* (LIMIT+1), encode(rows[:-1]),
               encode(rows[:-2]+rows[-1:]), encode(rows[:1]+rows[:1]+rows[2:]),
               raw.replace(b'"id":', b'"id":"duplicate","id":', 1)]
    for key, value in [('optimized', 0), ('optimized', 'false'), ('id', 'foreign'),
                       ('source_sha256', '0'*64), ('extra', True),
                       ('observation', dict(kind='value', value=True)),
                       ('observation', dict(kind='value', value=1.0)),
                       ('observation', dict(kind='value', value=2))]:
        changed = deepcopy(rows)
        changed[0][key] = value
        invalid.append(encode(changed))
    for key, value in [('cases', True), ('modes', 1), ('status', 'MATCH_ALL')]:
        changed = deepcopy(rows)
        changed[-1][key] = value
        invalid.append(encode(changed))
    for payload in invalid:
        try:
            validate(payload, cases)
        except ValueError:
            continue
        raise AssertionError('accepted invalid receipt')
    print(json.dumps(dict(status='HOST_SELF_TEST_ONLY', positive=2, negative=len(invalid), atto_guest_runs=0)))


def main():
    p = argparse.ArgumentParser()
    mode = p.add_mutually_exclusive_group(required=True)
    mode.add_argument('--self-test', action='store_true')
    mode.add_argument('--receipt', type=Path)
    args = p.parse_args()
    if args.self_test:
        self_test()
        return
    from conditional_corpus import corpus
    with args.receipt.open('rb') as f:
        raw = f.read(LIMIT+1)
    count = validate(raw, corpus())
    print(json.dumps(dict(status='RECEIPT_CONTENT_MATCH', records=count,
                          receipt_sha256=hashlib.sha256(raw).hexdigest())))


if __name__ == '__main__':
    main()
