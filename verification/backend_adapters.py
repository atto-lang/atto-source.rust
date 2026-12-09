#!/usr/bin/env python3
"""Conditional corpus adapters for trusted, locally built compilers only."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile
from types import SimpleNamespace
from corpus_gate import load, complete, MODES

DRIVER = r'''#include <stdint.h>
#include <inttypes.h>
#include <stdio.h>
extern int32_t oreslang_scalar_entry(int64_t,int64_t,int64_t,int64_t,int64_t*);
int main(void) {
    int64_t result=0;
    int32_t status=oreslang_scalar_entry(0,0,0,0,&result);
    if(status==0) { return printf("%" PRId64 "\n",result)<0 ? 74 : 0; }
    if(status==1) { fputs("E_OVERFLOW\n",stderr); return 70; }
    if(status==2) { fputs("E_DIVZERO\n",stderr); return 71; }
    return 74;
}
'''


def observe(p):
    if p.returncode==0 and not p.stderr and re.fullmatch(rb'-?(?:0|[1-9][0-9]{0,18})\n',p.stdout):
        n=int(p.stdout)
        if -(1<<63)<=n<(1<<63) and p.stdout==f'{n}\n'.encode():
            return dict(kind='value',value=n)
    if not p.stdout and (p.returncode,p.stderr) in ((70,b'E_OVERFLOW\n'),(71,b'E_DIVZERO\n')):
        return dict(kind={70:'overflow',71:'division_by_zero'}[p.returncode],value=None)
    raise ValueError('invalid guest envelope')


def call(args, timeout=30):
    return subprocess.run([str(x) for x in args],capture_output=True,timeout=timeout,check=False)


def run_case(backend, compiler, cc, include, source, opt):
    with tempfile.TemporaryDirectory(prefix='atto-adapter-') as temp:
        d=Path(temp)
        src=d/'case.atto'; src.write_bytes(source.encode('ascii'))
        artifact=d/('guest.cpp' if backend=='forge' else 'guest.o')
        exe=d/'guest'
        p=call([compiler,src,'-o',artifact] if backend=='forge' else [compiler,'emit-object',src])
        if p.returncode:
            # Never normalize a crash, partial artifact, or arbitrary error as conformance.
            status=2 if backend=='forge' else 1
            if p.returncode==status and not p.stdout and p.stderr and not artifact.exists() and not artifact.is_symlink() and not (d/'guest.cpp.part').exists():
                return dict(kind='reject_unqualified',diagnostic=p.stderr.decode('utf-8','replace')[:512])
            raise ValueError('invalid compiler failure envelope')
        if p.stderr: raise ValueError('unexpected compiler stderr')
        if backend=='forge':
            if p.stdout or not artifact.is_file() or artifact.is_symlink(): raise ValueError('missing generated C++')
            args=[cc,'-std=c++20','-Wall','-Wextra','-Werror',opt,'-I',include,artifact,'-o',exe]
        else:
            if not p.stdout.startswith(b'\x7fELF'): raise ValueError('missing ELF object')
            artifact.write_bytes(p.stdout)
            host=d/'driver.c'; host.write_text(DRIVER,encoding='ascii')
            args=[cc,'-std=c11','-Wall','-Wextra','-Werror',opt,host,artifact,'-o',exe]
        build=call(args,60)
        if build.returncode or not exe.is_file() or exe.is_symlink(): raise ValueError('native link/build failed')
        return observe(call([exe],5))


def classify(expected, actual):
    if expected['kind']=='reject' and actual['kind']=='reject_unqualified':
        return 'REJECTION_UNQUALIFIED'  # diagnostic parity needs a reviewed mapping
    return 'MATCH' if expected==actual else 'MISMATCH'


def self_test(cc):
    def proc(rc,out=b'',err=b''): return SimpleNamespace(returncode=rc,stdout=out,stderr=err)
    good=[(proc(0,b'42\n'),dict(kind='value',value=42)),
          (proc(0,b'-9223372036854775808\n'),dict(kind='value',value=-(1<<63))),
          (proc(0,b'9223372036854775807\n'),dict(kind='value',value=(1<<63)-1)),
          (proc(70,err=b'E_OVERFLOW\n'),dict(kind='overflow',value=None)),
          (proc(71,err=b'E_DIVZERO\n'),dict(kind='division_by_zero',value=None))]
    for p,want in good: assert observe(p)==want
    bad=[proc(0,b'42'),proc(0,b'042\n'),proc(0,b'-0\n'),proc(0,b'9223372036854775808\n'),
         proc(0,b'42\n',b'warning'),proc(70,b'0',b'E_OVERFLOW\n'),proc(70,err=b'E_DIVZERO\n'),proc(-11),proc(74)]
    for p in bad:
        try: observe(p)
        except ValueError: continue
        raise AssertionError('accepted malformed result')
    assert classify(dict(kind='reject',value='E_SYNTAX'),dict(kind='reject_unqualified',diagnostic='parse error'))=='REJECTION_UNQUALIFIED'
    assert classify(dict(kind='value',value=42),dict(kind='reject_unqualified',diagnostic='unsupported'))=='MISMATCH'
    # Independently compiled synthetic ABI stubs exercise the real C driver.
    # They are NOT Atto-generated objects or compiler guest receipts.
    rows=[(0,42,dict(kind='value',value=42)),(0,-42,dict(kind='value',value=-42)),
          (1,0,dict(kind='overflow',value=None)),(2,0,dict(kind='division_by_zero',value=None)),(3,0,None)]
    native=0
    with tempfile.TemporaryDirectory(prefix='atto-abi-selftest-') as temp:
        d=Path(temp); driver=d/'driver.c'; driver.write_text(DRIVER)
        for opt in ('-O0','-O2'):
            for status,value,want in rows:
                stub=d/'stub.c'; exe=d/'driver'
                stub.write_text('#include <stdint.h>\nint32_t oreslang_scalar_entry(int64_t a,int64_t b,int64_t c,int64_t d,int64_t *r){(void)a;(void)b;(void)c;(void)d;*r='+str(value)+';return '+str(status)+';}\n')
                p=call([cc,'-std=c11','-Wall','-Wextra','-Werror',opt,driver,stub,'-o',exe]); assert p.returncode==0,p.stderr
                q=call([exe],5)
                if want is None:
                    assert q.returncode==74 and not q.stdout and not q.stderr
                else: assert observe(q)==want
                native+=1
    print(json.dumps(dict(status='HOST_SELF_TEST_ONLY',envelope_checks=len(good)+len(bad)+2,synthetic_abi_runs=native,atto_guest_runs=0)))


def main():
    p=argparse.ArgumentParser(); p.add_argument('--self-test',action='store_true');p.add_argument('--cc',required=True)
    p.add_argument('--backend',choices=['forge','cranelift']);p.add_argument('--compiler');p.add_argument('--include');p.add_argument('--corpus')
    a=p.parse_args()
    cc=str(Path(a.cc).resolve(strict=True))
    if a.self_test: self_test(cc); return
    if not (a.backend and a.compiler and a.corpus) or (a.backend=='forge' and not a.include): p.error('backend/compiler/corpus and Forge include required')
    compiler=str(Path(a.compiler).resolve(strict=True)); include=str(Path(a.include).resolve(strict=True)) if a.include else None
    raw,cases=load(a.corpus); records=[]
    print(json.dumps(dict(backend=a.backend,compiler_sha256=hashlib.sha256(Path(compiler).read_bytes()).hexdigest(),corpus_sha256=hashlib.sha256(raw).hexdigest())))
    for case in cases:
        for opt in MODES:
            actual=run_case(a.backend,compiler,cc,include,case['source'],opt)
            status=classify(case['expected'],actual); records.append((case['id'],opt,status))
            print(json.dumps(dict(id=case['id'],link_or_cxx_opt=opt,source_sha256=hashlib.sha256(case['source'].encode('ascii')).hexdigest(),status=status,observation=actual)))
    # No overall parity pass from incomplete or merely unqualified negative cases.
    qualified=complete(records,cases)
    print(json.dumps(dict(status="MATCH_ALL" if qualified else "INCOMPLETE", records=len(records))))
    raise SystemExit(0 if qualified else 3)


if __name__=='__main__': main()
