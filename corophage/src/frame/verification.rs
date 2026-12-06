use super::*;

// Exercise the erased-pointer boundary with different frame layouts, panic
// cleanup, and a fresh frame constructed at exactly the retired address.
#[test]
fn verification_registry_unwind_and_address_reuse() {
    let mut storage = std::pin::pin!(Frame::<u8, u16>::new());
    let waker = Waker::noop();
    let stale = {
        let first = storage.as_ref().get_ref();
        let _registration = first.register(waker);
        let id = first.header.id.get().unwrap();
        let inner = std::pin::pin!(Frame::<[usize; 4], ()>::new());
        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _inner = inner.register(waker);
            // SAFETY: id belongs to first, whose type is used in the callback.
            assert_eq!(unsafe { with_frame(id, |f| ptr::eq(f, first)) }, Some(true));
            panic!("unwind the inner registration");
        }));
        assert!(unwind.is_err());
        assert!(ptr::eq(FRAMES.get(), &first.header));
        id
    };
    assert!(FRAMES.get().is_null());
    storage.as_mut().set(Frame::new());
    let second = storage.as_ref().get_ref();
    let _registration = second.register(waker);
    assert!(second.header.id.get() != Some(stale));
    // SAFETY: stale was issued to a frame of this same type.
    assert!(unsafe { with_frame::<u8, u16, _>(stale, |_| ()) }.is_none());
}

#[test]
fn verification_registry_migrates_between_polls() {
    let frame = Box::pin(Frame::<u8, u16>::new());
    let id = {
        let _registration = frame.register(Waker::noop());
        frame.header.id.get().unwrap()
    };
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                assert!(FRAMES.get().is_null());
                let _registration = frame.register(Waker::noop());
                // SAFETY: id was issued to this pinned frame before migration.
                assert_eq!(
                    unsafe { with_frame(id, |f| ptr::eq(f, &*frame)) },
                    Some(true)
                );
            })
            .join()
            .unwrap();
    });
    assert!(FRAMES.get().is_null());
}

#[test]
fn verification_body_drops_before_unread_resume() {
    use std::cell::RefCell;

    struct Record<'a>(&'a RefCell<Vec<&'static str>>, &'static str);
    impl Drop for Record<'_> {
        fn drop(&mut self) {
            self.0.borrow_mut().push(self.1);
        }
    }

    let order = RefCell::new(Vec::new());
    let body_record = Record(&order, "body");
    let body = async move {
        let _guard = body_record;
        std::future::pending::<()>().await;
    };
    // SAFETY: this body never starts a yielder.
    let mut generator = Box::pin(unsafe { Generator::<_, (), _>::new(body) });
    let mut cx = Context::from_waker(Waker::noop());
    assert!(
        generator
            .as_mut()
            .poll_resume(&mut cx, Some(Record(&order, "resume")))
            .is_pending()
    );
    drop(generator);
    assert_eq!(*order.borrow(), ["body", "resume"]);
}
