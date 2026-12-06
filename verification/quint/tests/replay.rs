use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use corophage::prelude::*;
use quint_connect::{Driver, State, Step, quint_run, quint_test, switch};
use serde::Deserialize;

struct Local;
struct Forwarded;
struct Stop;
struct Inner;
struct Outer;

macro_rules! unit_effect {
    ($effect:ty) => {
        impl Effect for $effect {
            type Resume<'a> = ();
            fn shorten_resume<'a: 'b, 'b>((): ()) {}
        }
    };
}
unit_effect!(Local);
unit_effect!(Forwarded);
unit_effect!(Stop);

#[derive(Clone, Copy)]
enum Command {
    Complete,
    ThrowInner,
    ThrowOuter,
    Cancel,
    WithdrawCancel,
    WithdrawThrow,
}

type Child = Effects![Local, Forwarded, Stop, Throw<Inner>, Throw<Outer>];
type Parent = Effects![Forwarded, Throw<Outer>];
type Trace = Rc<RefCell<Vec<String>>>;
type Gate = Rc<Cell<Option<Command>>>;

fn run(gate: Gate, calls: Trace) -> impl Future<Output = &'static str> {
    let child_gate = gate.clone();
    let child = Program::new(move |mut y: Yielder<'_, Child>| async move {
        y.yield_(Local).await;
        y.yield_(Forwarded).await;
        let cmd = poll_fn(|_| child_gate.get().map_or(Poll::Pending, Poll::Ready)).await;
        match cmd {
            Command::Complete => (),
            Command::ThrowInner => y.throw(Inner).await,
            Command::ThrowOuter | Command::WithdrawThrow => y.throw(Outer).await,
            Command::Cancel | Command::WithdrawCancel => y.yield_(Stop).await,
        }
    });
    let local = calls.clone();
    let stop = calls.clone();
    let child = child
        .handle(move |_: Local| {
            local.borrow_mut().push("local".into());
            Control::resume(())
        })
        .handle(move |_: Stop| {
            stop.borrow_mut().push("stop".into());
            Control::cancel()
        })
        .catch::<Inner, _, _, _>();
    let middle =
        Program::new(
            move |mut y: Yielder<'_, Parent>| async move { y.invoke_handled(child).await },
        );
    let root = Program::new(move |mut y: Yielder<'_, Parent>| async move {
        let mut invocation = pin!(y.invoke(middle));
        poll_fn(|cx| match invocation.as_mut().poll(cx) {
            Poll::Ready(Ok(())) => Poll::Ready("ok"),
            Poll::Ready(Err(Inner)) => Poll::Ready("inner"),
            Poll::Pending
                if matches!(
                    gate.get(),
                    Some(Command::WithdrawCancel | Command::WithdrawThrow)
                ) =>
            {
                // Same-poll winner of a select drops the pending invocation.
                Poll::Ready("withdrawn")
            }
            Poll::Pending => Poll::Pending,
        })
        .await
    })
    .handle(move |_: Forwarded| {
        calls.borrow_mut().push("root".into());
        Control::resume(())
    })
    .catch::<Outer, _, _, _>();
    async move {
        match root.run().await {
            Ok(Ok(result)) => result,
            Ok(Err(Outer)) => "outer",
            Err(Cancelled) => "cancelled",
        }
    }
}

#[derive(Default)]
struct Replay {
    calls: Trace,
    gate: Gate,
    future: Option<Pin<Box<dyn Future<Output = &'static str>>>>,
    outcome: String,
}

impl Replay {
    fn init(&mut self) {
        *self = Self::default();
        self.future = Some(Box::pin(run(self.gate.clone(), self.calls.clone())));
        self.outcome = "created".into();
    }

    fn poll(&mut self, command: Option<Command>) {
        self.gate.set(command);
        let future = self.future.as_mut().expect("init precedes poll");
        self.outcome = match future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Pending => "waiting",
            Poll::Ready(result) => result,
        }
        .into();
    }
}

#[derive(PartialEq, Debug, Deserialize)]
struct Observed {
    calls: Vec<String>,
    outcome: String,
}

impl State<Replay> for Observed {
    fn from_driver(driver: &Replay) -> quint_connect::Result<Self> {
        Ok(Self {
            calls: driver.calls.borrow().clone(),
            outcome: driver.outcome.clone(),
        })
    }
}

impl Driver for Replay {
    type State = Observed;
    fn config() -> quint_connect::Config {
        quint_connect::Config {
            state: &[],
            nondet: &["input"],
        }
    }
    fn step(&mut self, step: &Step) -> quint_connect::Result {
        switch!(step {
            Init => self.init(),
            PollToGate => self.poll(None),
            Complete => self.poll(Some(Command::Complete)),
            CatchInner => self.poll(Some(Command::ThrowInner)),
            CatchOuter => self.poll(Some(Command::ThrowOuter)),
            ObserveCancel => self.poll(Some(Command::Cancel)),
            WithdrawCancel => self.poll(Some(Command::WithdrawCancel)),
            WithdrawThrow => self.poll(Some(Command::WithdrawThrow)),
        })
    }
}

#[quint_test(spec = "invocation.qnt", test = "allOutcomes", max_samples = 1)]
fn each_outcome() -> impl Driver {
    Replay::default()
}

#[quint_run(spec = "invocation.qnt", max_steps = 2, max_samples = 30)]
fn generated_schedules() -> impl Driver {
    Replay::default()
}
