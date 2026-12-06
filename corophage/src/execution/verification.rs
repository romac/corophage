use super::*;
use crate::{Effect, Program, Yielder};
use frunk_core::coproduct::Coproduct::Inl;

struct Tick(u8);
impl Effect for Tick {
    type Resume<'r> = ();
    fn shorten_resume<'a: 'b, 'b>((): ()) {}
}

fn hold_across_reschedule(byte: u8, competitor: bool, previous: usize) {
    let _restore_test_thread = Budget::enter();
    DISPATCH_BUDGET.set(previous);
    {
        let _root = Budget::enter();
        assert_eq!(DISPATCH_BUDGET.get(), crate::ASYNC_DISPATCH_BUDGET);
        DISPATCH_BUDGET.set(0);
        let program = Program::new(
            move |mut y: Yielder<'_, crate::Effects![Tick]>| async move {
                y.yield_(Tick(byte)).await;
            },
        );
        let mut generator = std::pin::pin!(program.co.generator());
        let mut cx = Context::from_waker(Waker::noop());
        let mut root = Root::default();
        let mut stepper = Stepper {
            pending: None,
            resume: None,
            rescheduling: false,
        };
        assert!(
            stepper
                .poll_step(generator.as_mut(), &mut root, &mut cx)
                .is_pending()
        );
        assert!(matches!(stepper.pending, Some(Inl(Tick(x))) if x == byte));

        // Leave one credit at the end of the next root poll's other work.
        DISPATCH_BUDGET.set(1);
        if competitor {
            assert!(Budget::consume());
            assert!(
                stepper
                    .poll_step(generator.as_mut(), &mut root, &mut cx)
                    .is_pending()
            );
            DISPATCH_BUDGET.set(1);
        }
        let dispatch = stepper.poll_step(generator.as_mut(), &mut root, &mut cx);
        assert!(matches!(dispatch, Poll::Ready(Next::Effect(Inl(Tick(x)))) if x == byte));
        assert_eq!(DISPATCH_BUDGET.get(), 0);
        stepper.resume = Some(Inl(()));
        assert!(matches!(
            stepper.poll_step(generator.as_mut(), &mut root, &mut cx),
            Poll::Ready(Next::Complete(()))
        ));
    }
    assert_eq!(DISPATCH_BUDGET.get(), previous);
}

#[cfg(kani)]
#[kani::proof]
#[kani::unwind(6)]
fn held_effect_is_dispatched_once() {
    hold_across_reschedule(kani::any(), kani::any(), kani::any());
}

#[test]
fn verification_at_budget_boundary() {
    for competitor in [false, true] {
        hold_across_reschedule(42, competitor, 9);
    }
}
