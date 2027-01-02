import { startup } from './frontend.mjs';

// Emit checked operations over validated slots. The serial host owns inputs,
// checkpoint, generation and queue across replacement.
export function emit(p) {
  if (p.isolated) throw Error('E_UNSUPPORTED: isoactor scheduling');
  const expr = startup(
    p,
    (k) => 'data[' + k + ']',
    (op, a, b) => a + (op === '+' ? '.checked_add(' : '.checked_sub(') + b + ')?',
  );
  const lines = [
    'use atto_rust::runtime::startup::{Event,Worker};',
    'fn init(data:&[i64])->Option<i64>{',
    p.guard ? 'if data[' + p.guard.slot + ']==' + p.guard.excluded + 'i64{return None;}' : '',
    'Some(' + expr + ')}',
    'fn receive(state:&mut i64,n:i64)->Option<i64>{',
    p.counter ? 'if n==0 { *state=state.checked_div(n)?; }' : '',
    '*state=state.checked_add(n)?; Some(*state)}',
    'fn turn(actor:&mut Worker,n:i64)->Option<i64>{',
    'actor.send(n).unwrap();match actor.step(actor.generation()).expect("E_RESTART_LIMIT").unwrap(){',
    'Event::Reply(n)=>Some(n),Event::Restarted(_)=>None}}',
    'fn main(){',
  ];
  for (const [i, { args }] of p.instances.entries()) {
    const values = [];
    for (const a of args) {
      values[a.slot] = a.value + 'i64';
      if (a.trace) lines.push('print!("' + a.value + '");');
    }
    lines.push('let mut a' + i + '=Worker::spawn(&[' + values.join(',') + '],init,receive,' +
      (p.counter ? 16 : 0) + ',64,4096).expect("E_INIT_FAILURE");');
  }
  if (p.counter)
    lines.push('for line in std::io::stdin().lines(){if let Some(n)=turn(&mut a0,line.unwrap().parse().unwrap()){println!("{}",n);}}');
  else {
    for (const i of p.instances.keys()) lines.push('let r' + i + '=turn(&mut a' + i + ',0).unwrap();');
    for (const w of p.writes)
      lines.push('print!("{}",' + (typeof w === 'string' ? JSON.stringify(w) : 'r' + w) + ');');
  }
  return [...lines, '}'].join('\n');
}
