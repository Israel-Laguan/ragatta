use ragatta_sysmon::watchdog::{Heartbeat, Watchdog};
use std::{sync::mpsc, time::Duration};

#[test]
fn grace_is_bounded_and_only_applies_to_one_frame() {
    let hb = Heartbeat::new();
    let (tx, rx) = mpsc::sync_channel(2);
    let ms = Duration::from_millis;
    hb.beat_with_grace(ms(80));
    let watcher = Watchdog::spawn(hb.clone(), ms(20), move |d| tx.try_send(d).unwrap());
    assert!(rx.recv_timeout(ms(1000)).unwrap() > ms(100));
    assert!(rx.recv_timeout(ms(30)).is_err());
    hb.beat_with_grace(ms(5000));
    hb.beat();
    assert!(rx.recv_timeout(ms(1000)).unwrap() > ms(20));
    drop(watcher);
    assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected)));
}
