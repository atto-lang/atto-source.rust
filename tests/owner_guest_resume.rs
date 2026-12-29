use atto_rust::context::{Kind, Turn};
use atto_rust::owner::{Available, Space};
use atto_rust::{resume_guest, run_guest, GuestOutcome};
use std::num::NonZeroUsize;

#[test]
fn isolated_guest_keeps_credits_until_owner_consumes_reply() {
    let source = include_str!("../actors/isolated_async.atto");
    let mut space = Space::new(Kind::Actor, NonZeroUsize::new(1).unwrap(), 8);
    let full = space.available();
    let tx = space
        .run(1, |mut owner| {
            let GuestOutcome::Suspended(frame) = run_guest(source, &[3]).unwrap() else {
                panic!("guest did not suspend");
            };
            assert_eq!(frame.arg, 3);
            let (_, tx) = owner.park(frame, 8).unwrap();
            tx
        })
        .unwrap();
    let empty = Available { slots: 0, bytes: 0 };
    assert_eq!(space.available(), empty);
    std::thread::spawn(move || tx.publish(Box::new(103_i64.to_le_bytes())).unwrap())
        .join()
        .unwrap();
    assert_eq!(space.available(), empty);
    space
        .run(2, |mut owner| {
            let Some(Turn::Resume(frame, bytes)) = owner.poll() else {
                panic!("missing reply");
            };
            let value = i64::from_le_bytes(bytes.as_ref().try_into().unwrap());
            assert_eq!(
                resume_guest(source, &[3], &frame, value).unwrap(),
                GuestOutcome::Done(109)
            );
            assert!(owner.poll().is_none());
        })
        .unwrap();
    assert_eq!(space.available(), full);
}
