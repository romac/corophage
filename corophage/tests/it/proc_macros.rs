// Snapshots record stable diagnostics. Coverage builds use nightly, whose
// wording differs, and trybuild compiles these cases outside the coverage run.
#[cfg(not(any(miri, coverage_nightly)))]
#[test]
fn compile_fail_tests() {
    const TRYBUILD_CHILD: &str = "COROPHAGE_TRYBUILD_CHILD";

    if std::env::var_os(TRYBUILD_CHILD).is_none() {
        // Run trybuild in a child with Kache replay disabled. Cached
        // diagnostics can contain paths from the cache's build root, which
        // makes snapshots depend on the machine that populated the cache. The
        // child keeps this environment override isolated from other tests.
        let output = std::process::Command::new(
            std::env::current_exe().expect("test executable must have a path"),
        )
        .args(["--exact", "proc_macros::compile_fail_tests", "--nocapture"])
        .env(TRYBUILD_CHILD, "1")
        .env("KACHE_DISABLED", "1")
        .output()
        .expect("trybuild child process must start");

        assert!(
            output.status.success(),
            "trybuild child process failed\n\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        return;
    }

    let t = trybuild::TestCases::new();
    t.compile_fail("tests/compile_fail/*.rs");
}

use std::borrow::Cow;
use std::cell::{RefCell, RefMut};
use std::collections::HashMap;

use corophage::prelude::*;

// --- #[effect] tests ---

#[effect(bool)]
struct Ask(i32);

#[effect(())]
pub struct Log<'a>(pub &'a str);

#[effect(&'r str)]
struct GetConfig;

#[effect(&'r str)]
#[allow(dead_code)]
struct ResumeLifetimeNameCollision<'r>(&'r str);

fn resume_lifetime_is_independent<'effect, 'resume>(
    resume: <ResumeLifetimeNameCollision<'effect> as Effect>::Resume<'resume>,
) -> &'resume str {
    resume
}

#[effect(T)]
#[allow(dead_code)]
struct Identity<T: std::fmt::Debug>(T);

#[effect(())]
#[allow(dead_code)]
struct Unit;

#[effect]
struct DefaultUnitResume;

#[test]
fn test_effect_without_argument_resumes_with_unit() {
    let result = Program::new(
        |mut y: Yielder<'_, Effects![DefaultUnitResume]>| async move {
            let () = y.yield_(DefaultUnitResume).await;
            1
        },
    )
    .handle(|_: DefaultUnitResume| Control::resume(()))
    .run_sync();
    assert_eq!(result, Ok(1));
}

// Generic effects where the resume type references a type parameter.
// The macro automatically adds Send + Sync bounds on the impl
// for type parameters that appear in the resume type.
#[derive(Default)]
#[effect(S)]
pub struct GetState<S> {
    _marker: std::marker::PhantomData<S>,
}

#[effect(())]
pub struct SetState<S>(pub S);

// A generic borrowed resume needs a `'static` type parameter. The resume
// itself may still borrow short-lived data.
#[effect(&'r T)]
struct GetRef<T: Send + Sync + 'static>(std::marker::PhantomData<T>);

#[tokio::test]
#[cfg_attr(miri, ignore)]
async fn test_generic_borrowed_resume_with_static_parameter() {
    fn assert_send<T: Send>(value: T) -> T {
        value
    }

    let value = String::from("borrowed");
    let value_ref = &value;
    let program = Program::new(|mut y: Yielder<'_, Effects![GetRef<String>]>| async move {
        y.yield_(GetRef(std::marker::PhantomData)).await.len()
    });
    let future = assert_send(
        program
            .handle(|_: GetRef<String>| Control::resume(value_ref))
            .run(),
    );
    assert_eq!(future.await, Ok(8));
}

#[effect(Vec<u8>)]
#[allow(dead_code)]
struct NamedFields {
    path: String,
    recursive: bool,
}

// --- #[effectful] tests ---

#[effectful(Ask)]
fn simple_ask(x: i32) -> bool {
    yield_!(Ask(x))
}

#[effectful(Ask)]
fn arguments_named_like_generated_yielder(__y: i32, __corophage_yielder: i32) -> (i32, i32, bool) {
    (__y, __corophage_yielder, yield_!(Ask(__y)))
}

#[test]
fn test_simple_effectful() {
    let result = simple_ask(42)
        .handle(|Ask(n)| Control::resume(n > 10))
        .run_sync();

    assert_eq!(result, Ok(true));
}

// The generated yielder is hygienic, so race an operation by wrapping the
// awaiting macro in an async block.
#[effectful(Ask)]
fn ask_unless_ready(ready: bool) -> Option<bool> {
    tokio::select! {
        biased;
        answer = async { yield_!(Ask(20)) } => Some(answer),
        () = std::future::ready(()), if ready => None,
    }
}

#[test]
fn test_effectful_operations_inside_select() {
    let mut asked = 0;
    let mut run = |ready| {
        ask_unless_ready(ready)
            .handle(|Ask(n)| {
                asked += 1;
                Control::resume(n > 10)
            })
            .run_sync()
    };
    assert_eq!(run(false), Ok(Some(true)));
    // The ready branch wins in the poll that yielded Ask, which withdraws it.
    assert_eq!(run(true), Ok(None));
    assert_eq!(asked, 1);
}

#[test]
fn test_generated_yielder_does_not_shadow_arguments() {
    let result = arguments_named_like_generated_yielder(42, 7)
        .handle(|Ask(n)| Control::resume(n > 10))
        .run_sync();

    assert_eq!(result, Ok((42, 7, true)));
}

#[test]
fn test_resume_lifetime_does_not_conflict_with_effect_lifetime() {
    let resume = String::from("resume");

    assert_eq!(resume_lifetime_is_independent(resume.as_str()), "resume");
}

#[effectful]
fn borrowed_argument(value: &str) -> usize {
    value.len()
}

#[effectful]
fn advance_nested_reference(value: &mut &str) -> usize {
    *value = &value[1..];
    value.len()
}

#[effectful]
fn advance_placeholder_reference(value: &'_ mut &'_ str) -> usize {
    *value = &value[1..];
    value.len()
}

#[effectful('borrow)]
fn advance_with_named_outer_reference<'borrow>(value: &'borrow mut &str) -> usize {
    *value = &value[1..];
    value.len()
}

#[test]
fn test_effectful_nested_reference_lifetimes_allow_sequential_calls() {
    let text = String::from("abcde");
    let mut remaining = text.as_str();

    drop(advance_nested_reference(&mut remaining));
    assert_eq!(remaining, "abcde");
    assert_eq!(advance_nested_reference(&mut remaining).run_sync(), Ok(4));
    assert_eq!(advance_nested_reference(&mut remaining).run_sync(), Ok(3));
    assert_eq!(
        advance_placeholder_reference(&mut remaining).run_sync(),
        Ok(2)
    );
    assert_eq!(
        advance_with_named_outer_reference(&mut remaining).run_sync(),
        Ok(1)
    );
    assert_eq!(remaining, "e");
}

#[effectful(Log<'static>, send)]
fn increment_nested_mutable_reference(value: &mut &mut usize) -> usize {
    **value += 1;
    yield_!(Log("incremented"));
    **value
}

#[tokio::test]
#[cfg_attr(miri, ignore)]
async fn test_effectful_nested_mutable_references_with_send() {
    let mut count = 0;
    let mut reference = &mut count;

    for expected in 1..=2 {
        let future = increment_nested_mutable_reference(&mut reference)
            .handle(async |_: Log<'static>| {
                tokio::task::yield_now().await;
                Control::resume(())
            })
            .run();

        fn assert_send(_: &impl Send) {}
        assert_send(&future);
        assert_eq!(future.await, Ok(expected));
    }
    assert_eq!(count, 2);
}

#[effectful]
fn remove_empty_references(values: &mut Vec<&str>) -> usize {
    values.retain(|value| !value.is_empty());
    values.len()
}

#[test]
fn test_effectful_references_inside_invariant_wrappers() {
    let text = String::from("hello");
    let mut values = vec![text.as_str(), ""];

    assert_eq!(remove_empty_references(&mut values).run_sync(), Ok(1));
    assert_eq!(remove_empty_references(&mut values).run_sync(), Ok(1));
    assert_eq!(values, vec!["hello"]);
}

// Keep output elision in this regression even though the macro names input lifetimes.
#[allow(mismatched_lifetime_syntaxes)]
#[effectful]
fn return_borrowed_argument(value: &str) -> &str {
    &value[1..]
}

#[test]
fn test_effectful_reference_return_lifetime_elision() {
    let text = String::from("hello");
    assert_eq!(return_borrowed_argument(&text).run_sync(), Ok("ello"));
}

#[effectful]
fn borrowed_cow_argument(value: Cow<'_, str>) -> usize {
    value.len()
}

#[effectful]
fn nested_placeholder_arguments(values: Option<(Cow<'_, str>, [Cow<'_, str>; 1])>) -> usize {
    let (first, [second]) = values.unwrap();
    first.len() + second.len()
}

#[effectful]
fn independent_placeholder_arguments(value: RefMut<'_, Cow<'_, str>>, suffix: &str) -> usize {
    value.len() + suffix.len()
}

#[effectful]
fn placeholder_trait_object_arguments(
    boxed: Box<dyn std::fmt::Display + '_>,
    borrowed: &(dyn std::fmt::Display + '_),
) -> String {
    format!("{boxed}{borrowed}")
}

#[test]
fn test_effectful_placeholder_lifetimes_in_borrowed_wrappers() {
    let value = String::from("hello");
    assert_eq!(
        borrowed_cow_argument(Cow::Borrowed(&value)).run_sync(),
        Ok(5)
    );
    assert_eq!(
        borrowed_cow_argument(Cow::Owned(value.clone())).run_sync(),
        Ok(5)
    );
    assert_eq!(
        nested_placeholder_arguments(Some((Cow::Borrowed(&value), [Cow::Borrowed(&value)])))
            .run_sync(),
        Ok(10)
    );
    assert_eq!(
        placeholder_trait_object_arguments(Box::new(&value), &value.as_str()).run_sync(),
        Ok(String::from("hellohello"))
    );
}

#[test]
fn test_effectful_wrapper_lifetimes_remain_independent() {
    let value = String::from("hello");
    let cell = RefCell::new(Cow::Borrowed(value.as_str()));
    {
        let suffix = String::from("!");
        assert_eq!(
            independent_placeholder_arguments(cell.borrow_mut(), &suffix).run_sync(),
            Ok(6)
        );
    }
    // RefMut is invariant in its contents. Their lifetime must stay independent
    // of both the guard's borrow and the shorter-lived suffix above.
    assert_eq!(*cell.borrow(), "hello");
}

#[effectful]
fn placeholder_lifetime_name_collision<'__corophage_input_0>(
    value: Cow<'_, str>,
    suffix: &'__corophage_input_0 str,
    callback: fn(Cow<'_, str>) -> usize,
    higher_ranked: impl for<'__corophage_input_1> Fn(&'__corophage_input_1 str) -> usize,
) -> usize {
    let local = value.into_owned();
    callback(Cow::Borrowed(&local)) + higher_ranked(&local) + suffix.len()
}

#[test]
fn test_effectful_placeholder_lifetimes_avoid_name_collisions() {
    let value = String::from("hello");
    // Callback placeholders belong to the callback's signature, so they must
    // still accept a borrow of the local string created inside the computation.
    assert_eq!(
        placeholder_lifetime_name_collision(
            Cow::Borrowed(&value),
            "!",
            |value| value.len(),
            str::len,
        )
        .run_sync(),
        Ok(11)
    );
}

#[effectful('scope, send)]
fn explicit_sendable_placeholder_argument<'scope, T>(
    value: Cow<'_, str>,
    other: T,
    suffix: &'scope str,
) -> usize
where
    T: AsRef<str> + Send,
{
    value.len() + other.as_ref().len() + suffix.len()
}

#[tokio::test]
#[cfg_attr(miri, ignore)]
async fn test_effectful_placeholder_lifetimes_with_explicit_lifetime_and_send() {
    let value = String::from("hello");
    let suffix = String::from("!");
    let future =
        explicit_sendable_placeholder_argument(Cow::Borrowed(&value), &value, &suffix).run();

    fn assert_send(_: &impl Send) {}
    assert_send(&future);
    assert_eq!(future.await, Ok(11));
}

#[effectful('a)]
fn explicit_named_lifetime<'a>(value: &'a str) -> usize {
    value.len()
}

#[effectful('static,)]
fn explicit_static_lifetime() -> &'static str {
    "static"
}

#[effectful('_,)]
fn inferred_placeholder_lifetime(value: &str) -> usize {
    value.len()
}

#[effectful]
fn generic_argument<T>(value: T) {
    drop(value);
}

#[effectful]
fn impl_trait_argument(value: impl ToString) -> String {
    value.to_string()
}

// The type parameter appears only in the effect set and the result.
#[effectful(GetState<S>)]
fn effect_only_type_parameter<S: Send + Sync>() -> S {
    yield_!(GetState {
        _marker: std::marker::PhantomData,
    })
}

struct EffectfulMethods(String);

impl EffectfulMethods {
    #[effectful]
    fn borrowed_receiver(&self) -> usize {
        self.0.len()
    }

    #[effectful]
    fn measure_copy<'receiver>(&'receiver self, measure: fn(&str) -> usize) -> usize {
        // The callback must accept a borrow shorter than the receiver lifetime.
        let copy = self.0.clone();
        measure(&copy)
    }
}

#[test]
fn test_effectful_preserves_callback_lifetime_on_borrowed_method() {
    let value = EffectfulMethods(String::from("hello"));
    assert_eq!(value.measure_copy(str::len).run_sync(), Ok(5));
}

struct BorrowedEffectfulMethods<'a>(&'a str);

impl<'a> BorrowedEffectfulMethods<'a> {
    #[effectful('a, Log<'a>)]
    fn borrowed_impl_lifetime(&self) -> usize {
        yield_!(Log(self.0));
        self.0.len()
    }

    #[effectful('a)]
    fn associated_impl_lifetime(value: &'a str) -> &'a str {
        value
    }

    #[effectful('a, send)]
    fn sendable_impl_lifetime(self) -> &'a str {
        self.0
    }
}

#[test]
fn test_effectful_method_uses_enclosing_impl_lifetime() {
    let text = String::from("hello");
    let reader = BorrowedEffectfulMethods(&text);
    let mut logged = Vec::new();

    let result = reader
        .borrowed_impl_lifetime()
        .handle(|Log(message)| {
            logged.push(message);
            Control::resume(())
        })
        .run_sync();

    assert_eq!(result, Ok(5));
    assert_eq!(logged, vec!["hello"]);
}

#[test]
fn test_effectful_associated_function_uses_enclosing_impl_lifetime() {
    let text = String::from("hello");
    assert_eq!(
        BorrowedEffectfulMethods::associated_impl_lifetime(&text).run_sync(),
        Ok("hello")
    );
}

#[tokio::test]
#[cfg_attr(miri, ignore)]
async fn test_effectful_sendable_method_uses_enclosing_impl_lifetime() {
    let text = String::from("hello");
    let future = BorrowedEffectfulMethods(&text)
        .sendable_impl_lifetime()
        .run();

    fn assert_send(_: &impl Send) {}
    assert_send(&future);
    assert_eq!(future.await, Ok("hello"));
}

trait EffectfulRead<'a> {
    fn text(&self) -> &'a str;

    #[effectful('a)]
    fn default_program(&self) -> &'a str {
        self.text()
    }
}

impl<'a> EffectfulRead<'a> for BorrowedEffectfulMethods<'a> {
    fn text(&self) -> &'a str {
        self.0
    }
}

#[test]
fn test_effectful_default_method_uses_enclosing_trait_lifetime() {
    let text = String::from("hello");
    let reader = BorrowedEffectfulMethods(&text);
    assert_eq!(reader.default_program().run_sync(), Ok("hello"));
}

struct EnclosingLifetimeNameCollision<'__corophage_input_0>(&'__corophage_input_0 str);

impl<'__corophage_input_0> EnclosingLifetimeNameCollision<'__corophage_input_0> {
    #[effectful('__corophage_input_0)]
    fn with_suffix(&self, suffix: Cow<'_, str>) -> String {
        format!("{}{suffix}", self.0)
    }
}

#[test]
fn test_effectful_enclosing_lifetime_is_reserved_for_input_generation() {
    let text = String::from("hello");
    let reader = EnclosingLifetimeNameCollision(&text);
    let suffix = String::from("!");
    // The selected lifetime is visible only in the attribute, so collecting
    // lifetime names from the method signature alone would miss the collision.
    assert_eq!(
        reader.with_suffix(Cow::Borrowed(&suffix)).run_sync(),
        Ok(String::from("hello!"))
    );
}

#[test]
fn test_effectful_captures_ordinary_arguments() {
    let value = String::from("hello");

    assert_eq!(borrowed_argument(&value).run_sync(), Ok(5));
    assert_eq!(generic_argument(&value).run_sync(), Ok(()));
    assert_eq!(impl_trait_argument(&value).run_sync(), Ok(value.clone()));
    assert_eq!(
        EffectfulMethods(value).borrowed_receiver().run_sync(),
        Ok(5)
    );
}

// rustc reports unnecessary braces only for single-line blocks, so keep this
// body unformatted.
#[effectful]
#[deny(unused_braces)]
#[rustfmt::skip]
fn single_line_body(value: u32) -> u32 { value + 1 }

#[test]
fn test_effectful_single_line_body() {
    assert_eq!(single_line_body(1).run_sync(), Ok(2));
}

#[test]
fn test_effectful_type_parameter_used_only_by_effects() {
    let result = effect_only_type_parameter::<u32>()
        .handle(|_: GetState<u32>| Control::resume(7))
        .run_sync();
    assert_eq!(result, Ok(7));
}

#[test]
fn test_effectful_explicit_lifetime_forms() {
    let value = String::from("hello");

    assert_eq!(explicit_named_lifetime(&value).run_sync(), Ok(5));
    assert_eq!(explicit_static_lifetime().run_sync(), Ok("static"));
    assert_eq!(inferred_placeholder_lifetime(&value).run_sync(), Ok(5));
}

#[derive(Debug, PartialEq)]
struct Missing(&'static str);

#[effectful(Ask, Throw<Missing>)]
fn ask_or_throw(x: i32) -> usize {
    if x < 0 {
        throw!(Missing("negative"));
    }
    let answer: &str = if yield_!(Ask(x)) {
        "yes"
    } else {
        throw!(Missing("refused"))
    };
    answer.len()
}

#[test]
fn test_effectful_throw_in_statement_and_expression_position() {
    let run = |x, answer| {
        ask_or_throw(x)
            .handle(move |_: Ask| Control::resume(answer))
            .catch()
            .run_sync()
    };

    assert_eq!(run(1, true), Ok(Ok(3)));
    assert_eq!(run(1, false), Ok(Err(Missing("refused"))));
    assert_eq!(run(-1, true), Ok(Err(Missing("negative"))));
}

#[effectful(Ask)]
fn effectful_with_control_flow(x: i32) -> &'static str {
    if yield_!(Ask(x)) {
        return "yes";
    }
    "no"
}

#[test]
fn test_effectful_control_flow() {
    let result = effectful_with_control_flow(42)
        .handle(|_: Ask| Control::resume(true))
        .run_sync();

    assert_eq!(result, Ok("yes"));

    let result = effectful_with_control_flow(42)
        .handle(|_: Ask| Control::resume(false))
        .run_sync();

    assert_eq!(result, Ok("no"));
}

#[effectful(Ask, GetConfig)]
fn multi_effect() -> String {
    let config = yield_!(GetConfig);
    let answer = yield_!(Ask(42));
    format!("{config}: {answer}")
}

#[test]
fn test_multi_effect() {
    let result = multi_effect()
        .handle(|_: Ask| Control::resume(true))
        .handle(|_: GetConfig| Control::resume("cfg"))
        .run_sync();

    assert_eq!(result, Ok("cfg: true".to_string()));
}

#[effectful(Log<'a>)]
fn with_lifetime<'a>(msg: &'a str) -> () {
    yield_!(Log(msg));
}

#[test]
fn test_with_lifetime() {
    let msg = String::from("hello");
    let result = with_lifetime(&msg)
        .handle(|Log(s)| {
            println!("{s}");
            Control::resume(())
        })
        .run_sync();

    assert_eq!(result, Ok(()));
}

#[effectful(Ask)]
fn no_yields() -> i32 {
    42
}

#[test]
fn test_no_yields() {
    let result = no_yields()
        .handle(|_: Ask| Control::resume(false))
        .run_sync();

    assert_eq!(result, Ok(42));
}

#[effectful(Ask)]
fn yield_in_let() -> bool {
    let x = yield_!(Ask(1));
    let y = yield_!(Ask(2));
    x && y
}

#[test]
fn test_yield_in_let() {
    let result = yield_in_let()
        .handle(|Ask(n)| Control::resume(n > 0))
        .run_sync();

    assert_eq!(result, Ok(true));
}

#[effectful(Ask)]
fn yield_in_match(x: i32) -> &'static str {
    match yield_!(Ask(x)) {
        true => "yes",
        false => "no",
    }
}

#[test]
fn test_yield_in_match() {
    let result = yield_in_match(5)
        .handle(|Ask(n)| Control::resume(n == 5))
        .run_sync();

    assert_eq!(result, Ok("yes"));
}

#[effectful(Ask, send)]
fn sendable_prog(x: i32) -> bool {
    yield_!(Ask(x))
}

#[tokio::test]
#[cfg_attr(miri, ignore)]
async fn test_send_effectful() {
    let result = sendable_prog(42)
        .handle(async |Ask(n)| Control::resume(n > 10))
        .run()
        .await;

    assert_eq!(result, Ok(true));
}

// Test GAT resume type with #[effect]
#[effectful(GetConfig)]
fn use_gat_resume() -> String {
    let config = yield_!(GetConfig);
    config.to_owned()
}

#[test]
fn test_gat_resume() {
    let result = use_gat_resume()
        .handle(|_: GetConfig| Control::resume("hello"))
        .run_sync();

    assert_eq!(result, Ok("hello".to_string()));
}

// Test async execution
#[effectful(Ask)]
fn async_compatible(x: i32) -> bool {
    yield_!(Ask(x))
}

#[tokio::test]
#[cfg_attr(miri, ignore)]
async fn test_async_effectful() {
    let result = async_compatible(42)
        .handle(async |Ask(n)| Control::resume(n > 10))
        .run()
        .await;

    assert_eq!(result, Ok(true));
}

// --- Borrowed effects with #[effectful] ---

// Effect that borrows non-'static data from the caller's scope.
// #[effectful] works here because the borrowed data is passed
// as a function parameter rather than captured from an enclosing scope.
#[effectful(Log<'a>)]
fn log_borrowed<'a>(msg: &'a str) {
    yield_!(Log(msg));
}

#[test]
fn test_effectful_borrowed_effects() {
    let msg = String::from("hello from a local string");
    let result = log_borrowed(&msg)
        .handle(|Log(m)| {
            println!("{m}");
            Control::resume(())
        })
        .run_sync();

    assert_eq!(result, Ok(()));
}

// --- Borrowed resume types (GAT) with #[effectful] ---

#[effect(&'r str)]
struct Lookup<'a> {
    map: &'a HashMap<String, String>,
    key: &'a str,
}

// Effect with a GAT resume type (`&'r str`). The handler resumes
// with borrowed data instead of an owned value.
// #[effectful] works here because the HashMap reference is passed
// as a function parameter. Use Program::new directly when you need
// to capture borrows from an enclosing scope instead.
#[effectful(Lookup<'a>)]
fn lookup<'a>(map: &'a HashMap<String, String>) -> String {
    let host: &str = yield_!(Lookup { map, key: "host" });
    let port: &str = yield_!(Lookup { map, key: "port" });
    format!("{host}:{port}")
}

#[test]
fn test_effectful_gat_resume() {
    let map = HashMap::from([
        ("host".into(), "localhost".into()),
        ("port".into(), "5432".into()),
    ]);

    let result = lookup(&map)
        .handle(|Lookup { map, key }| {
            let value = map.get(key).unwrap();
            Control::resume(value.as_str())
        })
        .run_sync();

    assert_eq!(result, Ok("localhost:5432".to_string()));
}

// --- invoke! macro tests ---

#[effectful(Ask)]
fn sub_ask(x: i32) -> bool {
    yield_!(Ask(x))
}

#[effectful(Ask, Log<'static>)]
fn invoke_sub() -> bool {
    yield_!(Log("before"));
    let result = invoke!(sub_ask(42));
    yield_!(Log("after"));
    result
}

#[test]
fn test_invoke_macro() {
    let result = invoke_sub()
        .handle(|Ask(n)| Control::resume(n > 10))
        .handle(|_: Log<'static>| Control::resume(()))
        .run_sync();

    assert_eq!(result, Ok(true));
}

// --- invoke! + send macro tests ---

#[effectful(Ask, send)]
fn sub_ask_send(x: i32) -> bool {
    yield_!(Ask(x))
}

#[effectful(Ask, send)]
fn invoke_send_sub() -> bool {
    invoke!(sub_ask_send(42))
}

#[tokio::test]
#[cfg_attr(miri, ignore)]
async fn test_invoke_send() {
    let result = invoke_send_sub()
        .handle(async |Ask(n)| Control::resume(n > 10))
        .run()
        .await;

    assert_eq!(result, Ok(true));
}

#[effectful(Ask, Log<'static>, send)]
fn invoke_send_with_effects() -> bool {
    yield_!(Log("before"));
    let result = invoke!(sub_ask_send(42));
    yield_!(Log("after"));
    result
}

#[tokio::test]
#[cfg_attr(miri, ignore)]
async fn test_invoke_send_with_effects() {
    let result = invoke_send_with_effects()
        .handle(async |Ask(n)| Control::resume(n > 10))
        .handle(async |_: Log<'static>| Control::resume(()))
        .run()
        .await;

    assert_eq!(result, Ok(true));
}

// nested invoke in send context
#[effectful(Ask, send)]
fn invoke_send_nested_inner() -> bool {
    yield_!(Ask(42))
}

#[effectful(Ask, send)]
fn invoke_send_nested_outer() -> bool {
    invoke!(invoke_send_nested_inner())
}

#[tokio::test]
#[cfg_attr(miri, ignore)]
async fn test_invoke_send_nested() {
    let result = invoke_send_nested_outer()
        .handle(async |Ask(n)| Control::resume(n > 10))
        .run()
        .await;

    assert_eq!(result, Ok(true));
}

// overlapping resume types in send context
#[effect(())]
struct Ping;

#[effect(())]
struct Pong;

#[effectful(Ping, Pong, send)]
fn sub_ping_pong() -> () {
    yield_!(Ping);
    yield_!(Pong)
}

#[effectful(Ping, Pong, send)]
fn invoke_send_overlapping_resumes() -> () {
    invoke!(sub_ping_pong())
}

#[tokio::test]
#[cfg_attr(miri, ignore)]
async fn test_invoke_send_overlapping_resumes() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    let ping_count = Arc::new(AtomicU32::new(0));
    let pong_count = Arc::new(AtomicU32::new(0));
    let ping_handler_count = Arc::clone(&ping_count);
    let pong_handler_count = Arc::clone(&pong_count);
    let result = invoke_send_overlapping_resumes()
        .handle(move |_: Ping| {
            let ping_count = Arc::clone(&ping_handler_count);
            async move {
                ping_count.fetch_add(1, Ordering::Relaxed);
                Control::resume(())
            }
        })
        .handle(move |_: Pong| {
            let pong_count = Arc::clone(&pong_handler_count);
            async move {
                pong_count.fetch_add(1, Ordering::Relaxed);
                Control::resume(())
            }
        })
        .run()
        .await;

    assert_eq!(result, Ok(()));
    assert_eq!(ping_count.load(Ordering::Relaxed), 1);
    assert_eq!(pong_count.load(Ordering::Relaxed), 1);
}

// --- Spread syntax with #[effectful] ---

type AskAndConfig = Effects![Ask, GetConfig];

#[effectful(...AskAndConfig)]
fn spread_only() -> String {
    let config = yield_!(GetConfig);
    let answer = yield_!(Ask(42));
    format!("{config}: {answer}")
}

#[test]
fn test_spread_only() {
    let result = spread_only()
        .handle(|_: Ask| Control::resume(true))
        .handle(|_: GetConfig| Control::resume("cfg"))
        .run_sync();

    assert_eq!(result, Ok("cfg: true".to_string()));
}

type AskOnly = Effects![Ask];

#[effectful(GetConfig, ...AskOnly)]
fn spread_with_extra_effects() -> String {
    let config = yield_!(GetConfig);
    let answer = yield_!(Ask(42));
    format!("{config}: {answer}")
}

#[test]
fn test_spread_with_extra_effects() {
    let result = spread_with_extra_effects()
        .handle(|_: Ask| Control::resume(true))
        .handle(|_: GetConfig| Control::resume("val"))
        .run_sync();

    assert_eq!(result, Ok("val: true".to_string()));
}

type LogEffs<'a> = Effects![GetConfig, Log<'a>];

#[effectful('a, ...LogEffs<'a>)]
fn spread_with_lifetime<'a>(msg: &'a str) -> String {
    yield_!(Log(msg));
    let config = yield_!(GetConfig);
    config.to_owned()
}

#[test]
fn test_spread_with_lifetime() {
    let msg = String::from("hello");
    let result = spread_with_lifetime(&msg)
        .handle(|_: GetConfig| Control::resume("cfg"))
        .handle(|Log(s)| {
            assert_eq!(s, "hello");
            Control::resume(())
        })
        .run_sync();

    assert_eq!(result, Ok("cfg".to_string()));
}

#[effectful(...AskAndConfig, send)]
fn spread_with_send() -> String {
    let config = yield_!(GetConfig);
    let answer = yield_!(Ask(42));
    format!("{config}: {answer}")
}

#[tokio::test]
#[cfg_attr(miri, ignore)]
async fn test_spread_with_send() {
    let result = spread_with_send()
        .handle(async |_: Ask| Control::resume(true))
        .handle(async |_: GetConfig| Control::resume("cfg"))
        .run()
        .await;

    assert_eq!(result, Ok("cfg: true".to_string()));
}

// Test invoke! across spread-based and inline effectful functions
#[effectful(Log<'static>, ...AskAndConfig)]
fn spread_invoke_sub() -> bool {
    yield_!(Log("before"));
    let result = invoke!(sub_ask(42));
    yield_!(Log("after"));
    result
}

#[test]
fn test_spread_invoke() {
    let result = spread_invoke_sub()
        .handle(|Ask(n)| Control::resume(n > 10))
        .handle(|_: GetConfig| Control::resume("unused"))
        .handle(|_: Log<'static>| Control::resume(()))
        .run_sync();

    assert_eq!(result, Ok(true));
}

// --- Effects![] spread syntax ---

// Effects![...Alias] used directly with Program::new
type BaseEffs = Effects![Ask];
type ExtendedEffs = Effects![GetConfig, ...BaseEffs];

#[test]
fn test_effects_macro_spread() {
    let result = Program::new(|mut y: Yielder<'_, ExtendedEffs>| async move {
        let config = y.yield_(GetConfig).await;
        let answer = y.yield_(Ask(42)).await;
        format!("{config}: {answer}")
    })
    .handle(|_: GetConfig| Control::resume("cfg"))
    .handle(|Ask(n)| Control::resume(n > 10))
    .run_sync();

    assert_eq!(result, Ok("cfg: true".to_string()));
}

// --- Generic effects with #[effectful] ---

#[effectful(GetState<u64>, SetState<u64>)]
fn count_up() -> u64 {
    let a: u64 = yield_!(GetState::default());
    yield_!(SetState(a + 1));
    let b: u64 = yield_!(GetState::default());
    yield_!(SetState(b + 1));
    a + b
}

#[test]
fn test_effectful_generic_effects() {
    let mut state: u64 = 0;

    let result = count_up()
        .handle(|s: &mut u64, _: GetState<u64>| Control::resume(*s))
        .handle(|s: &mut u64, SetState(v)| {
            *s = v;
            Control::resume(())
        })
        .run_sync_stateful(&mut state);

    assert_eq!(result, Ok(1)); // 0 + 1
    assert_eq!(state, 2);
}

// --- invoke! with handled sub-programs ---

#[effect(Option<u64>)]
struct Fetch(u64);

#[derive(Debug, PartialEq)]
struct Unknown(u64);

#[effectful(Fetch, Log<'static>)]
fn load_all(ids: Vec<u64>) -> u64 {
    let mut total = 0;
    for id in ids {
        total += yield_!(Fetch(id)).unwrap_or(0);
    }
    yield_!(Log("loaded"));
    total
}

#[effectful(Fetch, Throw<Unknown>)]
fn fetch_or_throw(id: u64) -> u64 {
    match yield_!(Fetch(id)) {
        Some(value) => value,
        None => throw!(Unknown(id)),
    }
}

// Fetch is served from a local cache; Log reaches report's caller. The cache
// borrow lasts for the invocation only.
#[effectful(Fetch, Log<'static>)]
fn report(ids: Vec<u64>) -> (u64, usize) {
    let mut cache = HashMap::from([(1, 10), (2, 20)]);
    let total = invoke!(load_all(ids).with_state(&mut cache).handle(
        |cache: &mut HashMap<u64, u64>, Fetch(id)| Control::resume(cache.get(&id).copied())
    ));
    (total, cache.len())
}

#[effectful(Fetch, send)]
fn greet(id: u64) -> String {
    match invoke!(fetch_or_throw(id).catch()) {
        Ok(value) => format!("hello {value}"),
        Err(Unknown(id)) => format!("hello stranger {id}"),
    }
}

#[test]
fn test_invoke_selects_handled_invocation() {
    let mut logs = Vec::new();
    let result = report(vec![1, 2, 3])
        .handle(|_: Fetch| -> Control<Option<u64>> { unreachable!("served locally") })
        .handle(|Log(line)| {
            logs.push(line);
            Control::resume(())
        })
        .run_sync();

    assert_eq!(result, Ok((30, 2)));
    assert_eq!(logs, ["loaded"]);
}

#[test]
fn test_invoke_catches_inside_a_body() {
    let run = |id| {
        greet(id)
            .handle(|Fetch(id)| Control::resume((id == 1).then_some(7)))
            .run_sync()
    };

    assert_eq!(run(1), Ok("hello 7".to_string()));
    assert_eq!(run(2), Ok("hello stranger 2".to_string()));
}
