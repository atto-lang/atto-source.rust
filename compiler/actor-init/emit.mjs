import { startup } from './frontend.mjs';

// This engine currently provides scalar guest state machines and exclusive
// space leases. Generate a closed serial mailbox schedule around those APIs.
export function emit(p) {
  if (p.isolated) throw Error('E_UNSUPPORTED: isoactor scheduling');
  const expr = startup(
    p,
    (k) => '(' + 'x' + k + ')',
    (op, a, b) => a + ' ' + op + ' ' + b,
  );
  const params = p.fields.map((_, i) => 'x' + i + ': int').join(', ');
  const lines = [
    'use atto_rust::{GuestOutcome,run_guest,runtime::LeaseTable};',
    'fn guest(src:&str, args:&[i64])->i64{match run_guest(src,args).unwrap(){GuestOutcome::Done(n)=>n,_=>panic!("unexpected suspension")}}',
    'struct Actor { lease: LeaseTable, state:i64 }',
    'impl Actor { fn spawn(data:[i64;' + p.fields.length + '])->Self {',
    p.guard ? 'assert_ne!(data[' + p.guard.slot + '],' + p.guard.excluded + 'i64,"E_INIT_FAILURE");' : '',
    'let state=guest("pub fnc main(' + params + '): int { return ' + expr + '; }",&data);',
    'Self{lease:LeaseTable::new(),state} }',
    'fn receive(&mut self,n:i64)->i64{let token=self.lease.try_acquire(1).unwrap();',
    'self.state=guest("pub fnc main(total: int, delta: int): int { return total + delta; }",&[self.state,n]);',
    'self.lease.release(token).unwrap(); self.state } }',
    'fn main(){',
  ];
  for (const [i, { args }] of p.instances.entries()) {
    const values = [];
    for (const a of args) {
      values[a.slot] = a.value + 'i64';
      if (a.trace) lines.push('print!("' + a.value + '");');
    }
    lines.push(
      'let inputs' + i + '=[' + values.join(',') + '];let mut a' + i + '=Actor::spawn(inputs' + i + ');',
    );
  }
  if (p.counter)
    lines.push(
      'let mut restarts=0;for line in std::io::stdin().lines(){let n:i64=line.unwrap().parse().unwrap();if n==0 {assert!(restarts<16,"E_RESTART_LIMIT");restarts+=1;a0=Actor::spawn(inputs0);}else{println!("{}",a0.receive(n));}}',
    );
  else {
    for (const i of p.instances.keys()) lines.push('let r' + i + '=a' + i + '.receive(0);');
    for (const w of p.writes)
      lines.push('print!("{}",' + (typeof w === 'string' ? JSON.stringify(w) : 'r' + w) + ');');
  }
  return [...lines, '}'].join('\n');
}
