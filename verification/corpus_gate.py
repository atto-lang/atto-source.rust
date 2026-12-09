"""Fail-closed admission for the checked-in conditional parity corpus."""
import json
from pathlib import Path
from conditional_corpus import corpus

MAX_CORPUS_BYTES = 65536
MODES = ('-O0', '-O2')


def unique_object(pairs):
    out = {}
    for key, value in pairs:
        if key in out:
            raise ValueError('duplicate JSON key')
        out[key] = value
    return out


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(',', ':'), allow_nan=False)


def admit(raw):
    if not raw or len(raw) > MAX_CORPUS_BYTES:
        raise ValueError('corpus size outside bounds')
    cases = json.loads(raw, object_pairs_hook=unique_object)
    # Serialized comparison distinguishes Boolean and integer values, and
    # requires exactly the checked-in order, sources, IDs and expectations.
    if canonical(cases) != canonical(corpus()):
        raise ValueError('corpus does not match checked-in conditional cases')
    return cases


def load(path):
    with Path(path).open('rb') as f:
        raw = f.read(MAX_CORPUS_BYTES + 1)
    return raw, admit(raw)


def complete(records, cases):
    required = {(c['id'], mode) for c in cases for mode in MODES}
    if not required or len(records) != len(required):
        return False
    seen = set()
    for case_id, mode, status in records:
        key = (case_id, mode)
        if key not in required or key in seen or status != 'MATCH':
            return False
        seen.add(key)
    return seen == required


def self_test():
    from copy import deepcopy
    cases = corpus()
    assert admit(json.dumps(cases).encode()) == cases
    assert admit(canonical(cases).encode()) == cases
    mutants = [b'', b'[]', b'{}', b'null', b' '* (MAX_CORPUS_BYTES+1), b'not json']
    for change in ('remove', 'duplicate', 'reorder', 'source', 'expected', 'boolean', 'extra'):
        altered = deepcopy(cases)
        if change == 'remove': altered.pop()
        elif change == 'duplicate': altered[-1] = altered[0]
        elif change == 'reorder': altered.reverse()
        elif change == 'source': altered[0]['source'] += ' '
        elif change == 'expected': altered[0]['expected']['value'] = 41
        elif change == 'boolean': altered[0]['expected']['value'] = True
        elif change == 'extra': altered[0]['extra'] = 0
        mutants.append(json.dumps(altered).encode())
    mutants.append(json.dumps(cases).replace('"id":', '"id":"duplicate","id":', 1).encode())
    for raw in mutants:
        try: admit(raw)
        except (ValueError, UnicodeError): continue
        raise AssertionError('admitted invalid corpus')
    records = [(c['id'], m, 'MATCH') for c in cases for m in MODES]
    assert complete(records,cases)
    bad = [[], records[:-1], records[:-1]+[records[0]],
           records[:-1]+[('foreign','-O2','MATCH')],
           records[:-1]+[(records[-1][0],'-O3','MATCH')],
           records[:-1]+[(*records[-1][:2],'REJECTION_UNQUALIFIED')],
           records[:-1]+[(*records[-1][:2],'MISMATCH')]]
    for r in bad: assert not complete(r,cases)
    assert not complete([],[])
    print(json.dumps(dict(status='HOST_SELF_TEST_ONLY', corpus_positive=2,
        corpus_negative=len(mutants), coverage_positive=1, coverage_negative=len(bad)+1,
        required_records=len(records), atto_guest_runs=0)))


if __name__ == '__main__':
    self_test()
