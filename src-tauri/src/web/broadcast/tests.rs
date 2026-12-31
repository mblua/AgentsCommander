use super::*;

#[test]
fn drops_slow_client_when_queue_is_full() {
    let broadcaster = WsBroadcaster::new();
    let _slow_rx = broadcaster.subscribe();
    assert_eq!(broadcaster.client_count(), 1);

    for n in 0..WS_CLIENT_QUEUE_CAP {
        broadcaster.broadcast_event("tick", &serde_json::json!({ "n": n }));
        assert_eq!(broadcaster.client_count(), 1);
    }

    broadcaster.broadcast_event("tick", &serde_json::json!({ "n": "overflow" }));
    assert_eq!(broadcaster.client_count(), 0);
}

#[test]
fn a_poisoned_senders_lock_does_not_cascade() {
    let broadcaster = WsBroadcaster::new();
    let poisoner = broadcaster.clone();
    let joined = std::thread::spawn(move || {
        let _guard = poisoner
            .senders
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        panic!("poison the senders mutex on purpose");
    })
    .join();
    assert!(joined.is_err(), "the helper thread must have panicked");
    assert!(broadcaster.senders.is_poisoned());

    let mut rx = broadcaster.subscribe();
    broadcaster.broadcast_event("tick", &serde_json::json!({ "n": 1 }));
    broadcaster.broadcast_pty_output("session", b"x");
    assert_eq!(broadcaster.client_count(), 1);
    assert!(matches!(rx.try_recv(), Ok(WsOutMsg::Text(_))));
    assert!(matches!(rx.try_recv(), Ok(WsOutMsg::Binary(_))));
}

#[test]
fn private_events_share_the_broadcast_queue() {
    let owner = WsBroadcaster::new();
    let (client, mut rx) = owner.subscribe_client(true);
    let (other, mut peer) = owner.subscribe_client(false);
    assert!(client.authenticated());
    assert!(!other.authenticated());
    assert!(client.send_event("reply", &1.into()));
    assert_eq!(client.sender.strong_count(), 1);
    assert!(matches!(
        peer.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    ));
    owner.broadcast_event("later", &2.into());
    for event in ["reply", "later"] {
        let WsOutMsg::Text(text) = rx.try_recv().unwrap() else {
            panic!("expected text")
        };
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["event"],
            event
        );
    }
    assert!(peer.try_recv().is_ok());
}

#[tokio::test]
async fn overflow_closes_the_queue_even_with_a_retained_client() {
    for private in [false, true] {
        let owner = WsBroadcaster::new();
        let (client, mut rx) = owner.subscribe_client(true);
        for n in 0..=WS_CLIENT_QUEUE_CAP {
            if private {
                assert_eq!(
                    client.send_event("reply", &n.into()),
                    n < WS_CLIENT_QUEUE_CAP
                );
            } else {
                owner.broadcast_event("tick", &n.into());
            }
        }
        assert_eq!(owner.client_count(), 0);
        assert_eq!(client.sender.strong_count(), 0);
        assert!(client.sender.upgrade().is_none());
        for _ in 0..WS_CLIENT_QUEUE_CAP {
            assert!(rx.recv().await.is_some());
        }
        assert!(rx.recv().await.is_none());
        assert!(!client.send_event("late", &0.into()));
    }
}

#[test]
fn reply_removes_a_closed_receiver() {
    let owner = WsBroadcaster::new();
    let (client, rx) = owner.subscribe_client(true);
    drop(rx);
    assert!(!client.send_event("late", &0.into()));
    assert_eq!(owner.client_count(), 0);
}
