use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::core_interfaces::WL_REGISTRY_INTERFACE;
struct SyncData(AtomicBool);

impl client_rs::ObjectData for SyncData {
    fn event(
        self: Arc<Self>,
        _: &client_rs::Backend,
        msg: Message<client_rs::ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn client_rs::ObjectData>> {
        assert_eq!(msg.opcode, 0);
        assert!(matches!(&msg.args[..], [Argument::Uint(_)]));
        self.0.store(true, Ordering::SeqCst);
        None
    }

    fn destroyed(&self, _: client_rs::ObjectId) {}
}

impl client_sys::ObjectData for SyncData {
    fn event(
        self: Arc<Self>,
        _: &client_sys::Backend,
        msg: Message<client_sys::ObjectId, OwnedFd>,
    ) -> Option<Arc<dyn client_sys::ObjectData>> {
        assert_eq!(msg.opcode, 0);
        assert!(matches!(&msg.args[..], [Argument::Uint(_)]));
        self.0.store(true, Ordering::SeqCst);
        None
    }

    fn destroyed(&self, _: client_sys::ObjectId) {}
}

// send a wl_display.sync request and receive the response
expand_test!(sync, {
    let (tx, rx) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut server = server_backend::Backend::new().unwrap();
    let _client_id = server.handle().insert_client(rx, Arc::new(())).unwrap();
    let client = client_backend::Backend::connect(tx).unwrap();

    // send the request
    let client_display = client.display_id();
    let sync_data = Arc::new(SyncData(AtomicBool::new(false)));
    let sync_id = client
        .send_request(
            message!(client_display, 0, [Argument::NewId(client_backend::ObjectId::null())]),
            Some(sync_data.clone()),
            Some((&interfaces::WL_CALLBACK_INTERFACE, 1)),
        )
        .unwrap();
    client.flush().unwrap();

    std::thread::sleep(std::time::Duration::from_millis(10));

    // process it server-side
    server.dispatch_all_clients(&mut ()).unwrap();
    server.flush(None).unwrap();

    std::thread::sleep(std::time::Duration::from_millis(10));

    // ensure the answer is received client-side
    client.prepare_read().unwrap().read().unwrap();
    assert!(sync_data.0.load(Ordering::SeqCst));
    // and the sync object should be dead
    assert!(client.get_data(sync_id).is_err());
});

expand_test!(panic test_bad_placeholder, {
    let (tx, rx) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut server = server_backend::Backend::new().unwrap();
    let _client_id = server.handle().insert_client(rx, Arc::new(())).unwrap();
    let client = client_backend::Backend::connect(tx).unwrap();

    // send the request
    let client_display = client.display_id();
    let sync_data = Arc::new(SyncData(AtomicBool::new(false)));
    let sync_id = client
        .send_request(
            message!(client_display, 0, [Argument::NewId(client_backend::ObjectId::null())]),
            Some(sync_data.clone()),
            Some((&interfaces::WL_REGISTRY_INTERFACE, 1))
        )
        .unwrap();
    client.flush().unwrap();

    std::thread::sleep(std::time::Duration::from_millis(10));

    // process it server-side
    server.dispatch_all_clients(&mut ()).unwrap();
    server.flush(None).unwrap();

    std::thread::sleep(std::time::Duration::from_millis(10));

    // ensure the answer is received client-side
    client.prepare_read().unwrap().read().unwrap();
    assert!(sync_data.0.load(Ordering::SeqCst));
    // and the sync object should be dead
    assert!(client.get_data(sync_id).is_err());
});

expand_test!(panic test_bad_signature, {
    let (tx, rx) = std::os::unix::net::UnixStream::pair().unwrap();
    let mut server = server_backend::Backend::new().unwrap();
    let _client_id = server.handle().insert_client(rx, Arc::new(())).unwrap();
    let client = client_backend::Backend::connect(tx).unwrap();

    // send the request
    let client_display = client.display_id();
    let sync_data = Arc::new(SyncData(AtomicBool::new(false)));
    let sync_id = client
        .send_request(message!(client_display, 0, [Argument::Uint(1)]), Some(sync_data.clone()), None)
        .unwrap();
    client.flush().unwrap();

    std::thread::sleep(std::time::Duration::from_millis(10));

    // process it server-side
    server.dispatch_all_clients(&mut ()).unwrap();
    server.flush(None).unwrap();

    std::thread::sleep(std::time::Duration::from_millis(10));

    // ensure the answer is received client-side
    client.prepare_read().unwrap().read().unwrap();
    assert!(sync_data.0.load(Ordering::SeqCst));
    // and the sync object should be dead
    assert!(client.get_data(sync_id).is_err());
});

struct Gone(AtomicBool);

impl server_rs::ClientData for Gone {
    fn disconnected(&self, _: server_rs::ClientId, _: server_rs::DisconnectReason) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn a_busy_client_leaves_room_for_the_next_one() {
    const ASKED: usize = 1000;
    let mut server = server_rs::Backend::new().unwrap();
    let connect = || {
        let (tx, rx) = std::os::unix::net::UnixStream::pair().unwrap();
        let gone = Arc::new(Gone(AtomicBool::new(false)));
        server.handle().insert_client(rx, gone.clone()).unwrap();
        (client_rs::Backend::connect(tx).unwrap(), gone)
    };
    let heard = Arc::new(SyncData(AtomicBool::new(false)));
    let ask = |client: &client_rs::Backend, opcode, interface| {
        client
            .send_request(
                message!(
                    client.display_id(),
                    opcode,
                    [Argument::NewId(client_rs::ObjectId::null())]
                ),
                Some(heard.clone()),
                Some((interface, 1)),
            )
            .unwrap();
    };
    let (busy, busy_gone) = connect();
    let (next, _) = connect();
    // With no global, nobody answers a wl_display.get_registry.
    for _ in 0..ASKED {
        ask(&busy, 1, &WL_REGISTRY_INTERFACE);
    }
    ask(&next, 0, &interfaces::WL_CALLBACK_INTERFACE);
    busy.flush().unwrap();
    next.flush().unwrap();

    let mut handled = server.dispatch_all_clients(&mut ()).unwrap();
    assert!((2..ASKED).contains(&handled), "{handled} at once");
    server.flush(None).unwrap();
    next.prepare_read().unwrap().read().unwrap();
    assert!(heard.0.load(Ordering::SeqCst));

    // What a client sent before it hung up is still handled.
    drop(busy);
    while readable(&server) {
        assert!(!busy_gone.0.load(Ordering::SeqCst), "gone after {handled}");
        handled += server.dispatch_all_clients(&mut ()).unwrap();
    }
    assert_eq!(handled, ASKED + 1);
    assert!(busy_gone.0.load(Ordering::SeqCst));
}
