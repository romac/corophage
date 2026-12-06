use std::pin::pin;
use std::task::{Context, Poll, Waker};

use frunk_core::coproduct::Coproduct::{Inl, Inr};
use frunk_core::hlist;
use frunk_core::indices::{Here, There};

use crate::coproduct::dispatch::Dispatch;
use crate::{Control, Effect, EmbedEffect, ProjectResume, Resumes};

struct A(u8);
struct B(u8);
struct Extra;

macro_rules! byte_resume {
    ($effect:ty) => {
        impl Effect for $effect {
            type Resume<'r> = u8;
            fn shorten_resume<'a: 'b, 'b>(value: u8) -> u8 {
                value
            }
        }
    };
}

byte_resume!(A);
byte_resume!(B);
byte_resume!(Extra);

type Child = Effects![B, A];
type Parent = Effects![A, Extra, B];
type Positions = frunk_core::HList![There<There<Here>>, Here];

fn check_routing(is_b: bool, byte: u8) {
    let child: Child = if is_b {
        Inl(B(byte))
    } else {
        Inr(Inl(A(byte)))
    };
    let parent: Parent = EmbedEffect::<Parent, Positions>::embed(child);
    let mut handlers = hlist![
        |B(x)| Control::resume(!x),
        |A(x)| Control::resume(x),
        |_: Extra| -> Control<u8> { panic!("outside child subset") }
    ];
    let dispatch = <Parent as Dispatch<'_, Parent, _, _, _>>::dispatch(parent, (), &mut handlers);
    let Poll::Ready(Control::Resume(resume)) =
        pin!(dispatch).poll(&mut Context::from_waker(Waker::noop()))
    else {
        panic!("synchronous handlers always resume here");
    };
    let result = <Resumes<'_, Parent> as ProjectResume<'_, Child, Positions>>::project(resume);
    match result {
        Inl(value) => assert!(is_b && value == !byte),
        Inr(Inl(value)) => assert!(!is_b && value == byte),
        Inr(Inr(never)) => match never {},
    }
}

#[cfg(kani)]
#[kani::proof]
fn reordered_subset_routes_resume_to_origin() {
    check_routing(kani::any(), kani::any());
}

#[test]
fn every_byte_in_both_branches() {
    for byte in 0..=u8::MAX {
        check_routing(false, byte);
        check_routing(true, byte);
    }
}
