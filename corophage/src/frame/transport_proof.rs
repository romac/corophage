use super::*;
use crate::Effect;
use frunk_core::coproduct::Coproduct::Inl;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Payload<'a>(u8, &'a AtomicUsize);

impl Drop for Payload<'_> {
    fn drop(&mut self) {
        self.1.fetch_add(1, Ordering::Relaxed);
    }
}

struct Ask<'a>(Payload<'a>);

impl<'a> Effect for Ask<'a> {
    type Resume<'r> = Payload<'a>;
    fn shorten_resume<'long: 'short, 'short>(value: Payload<'a>) -> Payload<'a> {
        value
    }
}

type Row<'a> = crate::Effects![Ask<'a>];

// Manually schedule the owner between body polls. Each body poll and each
// operation drop runs with the real frame registered, as in Generator.
fn check_transport(byte: u8, before: bool, discard: bool, repoll: bool) {
    let offered = AtomicUsize::new(0);
    let answered = AtomicUsize::new(0);
    let frame = std::pin::pin!(Frame::<Row<'_>, Resumes<'_, Row<'_>>>::new());
    let cx = &mut Context::from_waker(Waker::noop());
    let owner = Waker::noop();
    let reference = {
        let _guard = frame.register(owner);
        // SAFETY: this simulated body's owner just registered the exact row.
        unsafe { start::<Row<'_>>() }
    };
    let mut calls = 0;
    let mut handle = |expected| {
        let Slot::Yielded(Inl(Ask(value))) = frame.replace(Slot::Empty) else {
            panic!("expected exactly one offered effect");
        };
        assert_eq!(value.0, expected);
        calls += 1;
        assert!(matches!(
            frame.replace(Slot::Resumed(Inl(Payload(value.0, &answered)))),
            Slot::Empty
        ));
    };
    let operation =
        |value| RawYield::new(reference.operation(), Inl(Ask(Payload(value, &offered))));
    let mut first = Some(operation(byte));
    {
        let _guard = frame.register(owner);
        let mut pending = Pin::new(first.as_mut().unwrap());
        assert!(pending.as_mut().poll(cx).is_pending());
        if repoll {
            assert!(pending.poll(cx).is_pending());
        }
        if before {
            // A competing branch wins before this body poll returns.
            drop(first.take());
            assert!(frame.is_empty());
        }
    }
    if let Some(mut first) = first {
        handle(byte);
        let _guard = frame.register(owner);
        if !discard {
            let Poll::Ready(Inl(value)) = Pin::new(&mut first).poll(cx) else {
                panic!("missing first resume");
            };
            assert_eq!(value.0, byte);
        }
        drop(first);
        assert!(frame.is_empty());
    }
    let mut second = operation(!byte);
    {
        let _guard = frame.register(owner);
        assert!(Pin::new(&mut second).poll(cx).is_pending());
    }
    handle(!byte);
    {
        let _guard = frame.register(owner);
        let Poll::Ready(Inl(value)) = Pin::new(&mut second).poll(cx) else {
            panic!("missing second resume");
        };
        assert_eq!(value.0, !byte);
        drop(second);
    }
    assert!(frame.is_empty());
    assert_eq!(calls, if before { 1 } else { 2 });
    assert_eq!(offered.load(Ordering::Relaxed), 2);
    assert_eq!(answered.load(Ordering::Relaxed), calls);
}

#[cfg(kani)]
#[kani::proof]
#[kani::unwind(2)]
fn verification_withdrawal() {
    check_transport(kani::any(), kani::any(), kani::any(), kani::any());
}

#[test]
fn verification_poll_and_drop_schedules() {
    for before in [false, true] {
        for discard in [false, true] {
            for repoll in [false, true] {
                check_transport(42, before, discard, repoll);
            }
        }
    }
}
