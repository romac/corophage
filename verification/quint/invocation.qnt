module invocation {
  type Input = Init | PollToGate | Complete | CatchInner | CatchOuter | ObserveCancel | WithdrawCancel | WithdrawThrow
  var input: Input
  var outcome: str
  var calls: List[str]

  action init = all { input' = Init, outcome' = "created", calls' = [] }
  // First external poll dispatches a local effect and a forwarded effect,
  // then the child suspends on an ordinary future.
  action pollToGate = all {
    input' = PollToGate, outcome == "created", outcome' = "waiting",
    calls' = ["local", "root"],
  }

  action finish(command: Input, result: str, cancelCalled: bool): bool = all {
    input' = command, outcome == "waiting", outcome' = result,
    calls' = if (cancelCalled) calls.append("stop") else calls,
  }

  action complete = finish(Complete, "ok", false)
  action catchInner = finish(CatchInner, "inner", false)
  action catchOuter = finish(CatchOuter, "outer", false)
  action observeCancel = finish(ObserveCancel, "cancelled", true)
  action withdrawCancel = finish(WithdrawCancel, "withdrawn", true)
  action withdrawThrow = finish(WithdrawThrow, "withdrawn", false)

  action step = any {
    pollToGate, complete, catchInner, catchOuter,
    observeCancel, withdrawCancel, withdrawThrow,
  }

  run allOutcomes = init.then(pollToGate).then(complete)
    .then(init).then(pollToGate).then(catchInner)
    .then(init).then(pollToGate).then(catchOuter)
    .then(init).then(pollToGate).then(observeCancel)
    .then(init).then(pollToGate).then(withdrawCancel)
    .then(init).then(pollToGate).then(withdrawThrow)
}
