//! Background worker: owns the single TCP session to the speaker.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use kef_protocol::*;

#[derive(Clone, Debug, PartialEq)]
pub enum LinkState {
    Connecting,
    Online,
    Released,
    Offline(String),
}

#[derive(Clone, Debug)]
pub enum Cmd {
    Connect,
    Refresh,
    Release,
    SetAddress(String, u16),
    SetVolume(u8),
    ToggleMute,
    SetInput(Input),
    SetPower(bool),
    SetStandby(u8),
    SetOrientation(bool),
    SetEq(EqField, f32),
    Transport(TransportAction),
    Quit,
}

#[derive(Clone, Debug)]
pub enum Evt {
    Link(LinkState),
    State(SpeakerState),
    Info(SpeakerInfo),
    Error(String),
}

pub struct Handle {
    pub tx: Sender<Cmd>,
    pub rx: Receiver<Evt>,
}

/// Poll every second while the user is active; release the socket 15 s after
/// the last action (the speaker's control server is single-session).
const POLL_INTERVAL: Duration = Duration::from_secs(1);
const ACTIVE_WINDOW: Duration = Duration::from_secs(20);
const IDLE_RELEASE: f64 = 15.0;

pub fn spawn(host: String, port: u16, ctx: egui::Context) -> Handle {
    let (tx, cmd_rx) = channel::<Cmd>();
    let (evt_tx, rx) = channel::<Evt>();
    thread::Builder::new()
        .name("kef-worker".to_string())
        .spawn(move || run(host, port, cmd_rx, evt_tx, ctx))
        .expect("spawn worker thread");
    Handle { tx, rx }
}

fn emit(evt: &Sender<Evt>, ctx: &egui::Context, e: Evt) {
    let _ = evt.send(e);
    ctx.request_repaint();
}

/// Burst coalescing: only the last SetVolume / SetEq(field) in a batch matters.
fn coalesce(cmds: Vec<Cmd>) -> Vec<Cmd> {
    let mut seen: Vec<&'static str> = Vec::new();
    let mut out = Vec::new();
    for c in cmds.into_iter().rev() {
        let key: &'static str = match &c {
            Cmd::SetVolume(_) => "volume",
            Cmd::SetEq(EqField::Desk, _) => "desk",
            Cmd::SetEq(EqField::Wall, _) => "wall",
            _ => "",
        };
        if key.is_empty() {
            out.push(c);
        } else if !seen.contains(&key) {
            seen.push(key);
            out.push(c);
        }
    }
    out.reverse();
    out
}

fn apply(svc: &mut KefService, cmd: Cmd, evt: &Sender<Evt>, ctx: &egui::Context) {
    let res: Result<(), ProtoError> = match cmd {
        Cmd::SetVolume(v) => svc.set_volume(v),
        Cmd::ToggleMute => svc.toggle_mute(),
        Cmd::SetInput(i) => svc.set_input(i),
        Cmd::SetPower(on) => svc.set_power(on),
        Cmd::SetStandby(m) => svc.set_standby(m),
        Cmd::SetOrientation(inv) => svc.set_orientation(inv),
        Cmd::SetEq(f, db) => svc.set_eq(f, db),
        Cmd::Transport(a) => svc.transport(a),
        _ => Ok(()),
    };
    if let Err(e) = res {
        emit(evt, ctx, Evt::Error(e.0));
    }
}

fn run(
    mut host: String,
    mut port: u16,
    cmd_rx: Receiver<Cmd>,
    evt: Sender<Evt>,
    ctx: egui::Context,
) {
    let mut svc = KefService::new(&host, port);
    let mut last_activity = Instant::now();
    let mut last_poll = Instant::now() - POLL_INTERVAL;
    let mut online = false;
    let mut offline_reported: Option<String> = None;

    loop {
        let mut cmds: Vec<Cmd> = Vec::new();
        match cmd_rx.recv_timeout(Duration::from_millis(100)) {
            Ok(c) => {
                cmds.push(c);
                while let Ok(c2) = cmd_rx.try_recv() {
                    cmds.push(c2);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }

        let mut shutdown = false;
        let mut dirty = false;
        let mut reconnect = false;
        let mut released = false;

        for c in coalesce(cmds) {
            match c {
                Cmd::Quit => {
                    shutdown = true;
                    svc.client.close();
                    break;
                }
                Cmd::Connect => {
                    last_activity = Instant::now();
                    reconnect = true;
                    dirty = true;
                }
                Cmd::SetAddress(h, p) => {
                    host = h;
                    port = p;
                    svc = KefService::new(&host, port);
                    online = false;
                    offline_reported = None;
                    reconnect = true;
                    dirty = true;
                    last_activity = Instant::now();
                }
                Cmd::Refresh => {
                    last_activity = Instant::now();
                    svc.invalidate_info();
                    let info = svc.read_info();
                    emit(&evt, &ctx, Evt::Info(info));
                    dirty = true;
                }
                Cmd::Release => {
                    svc.client.close();
                    online = false;
                    offline_reported = None;
                    released = true;
                }
                other => {
                    last_activity = Instant::now();
                    apply(&mut svc, other, &evt, &ctx);
                    dirty = true;
                }
            }
        }
        if shutdown {
            break;
        }

        if released {
            emit(&evt, &ctx, Evt::Link(LinkState::Released));
        }
        if reconnect && !online {
            emit(&evt, &ctx, Evt::Link(LinkState::Connecting));
        }

        let now = Instant::now();
        let engaged = now.duration_since(last_activity) < ACTIVE_WINDOW;
        if (dirty || reconnect) && engaged {
            // poll immediately after a command / reconnect
            last_poll = now - POLL_INTERVAL;
        }

        if engaged && now.duration_since(last_poll) >= POLL_INTERVAL {
            last_poll = now;
            match svc.read_state() {
                Ok(st) => {
                    if !online || offline_reported.is_some() {
                        online = true;
                        offline_reported = None;
                        emit(&evt, &ctx, Evt::Link(LinkState::Online));
                        let info = svc.read_info();
                        emit(&evt, &ctx, Evt::Info(info));
                    }
                    emit(&evt, &ctx, Evt::State(st));
                }
                Err(e) => {
                    online = false;
                    let msg = e.0;
                    if offline_reported.as_deref() != Some(msg.as_str()) {
                        offline_reported = Some(msg.clone());
                        emit(&evt, &ctx, Evt::Link(LinkState::Offline(msg)));
                    }
                }
            }
        } else if !engaged && svc.client.is_connected() && svc.client.idle_seconds() > IDLE_RELEASE {
            svc.client.close();
            online = false;
            offline_reported = None;
            emit(&evt, &ctx, Evt::Link(LinkState::Released));
        }
    }

    svc.client.close();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// Minimal mock speaker: answers 'G'/'S' frames against an in-memory register map.
    fn spawn_mock() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let regs: Arc<Mutex<HashMap<u8, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::from([
                (REG_VOLUME, vec![42u8]),
                (REG_SOURCE, vec![0x12u8]),
                (REG_DESK_DB, vec![encode_db(-3.0)]),
                (REG_WALL_DB, vec![0xFFu8]),
                (REG_MODEL, b"<Model>SP3994</Model>".to_vec()),
            ])));
            for conn in listener.incoming() {
                let Ok(mut sock) = conn else { continue };
                let regs = regs.clone();
                std::thread::spawn(move || {
                    use std::io::{Read, Write};
                    let mut buf: Vec<u8> = Vec::new();
                    let mut tmp = [0u8; 512];
                    loop {
                        let n = match sock.read(&mut tmp) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        buf.extend_from_slice(&tmp[..n]);
                        while buf.len() >= 3 {
                            match buf[0] {
                                b'G' => {
                                    let reg = buf[1];
                                    buf.drain(..3);
                                    let p = regs.lock().unwrap().get(&reg).cloned();
                                    match p {
                                        Some(p) => {
                                            let mut out = vec![b'R', reg, 0x80 + p.len() as u8];
                                            out.extend_from_slice(&p);
                                            out.push(0);
                                            let _ = sock.write_all(&out);
                                        }
                                        None => {
                                            let _ = sock.write_all(&[b'R', UNSUPPORTED, 0xFF]);
                                        }
                                    }
                                }
                                b'S' => {
                                    let reg = buf[1];
                                    let ln = buf[2];
                                    if ln < 0x80 {
                                        buf.drain(..1);
                                        continue;
                                    }
                                    let plen = (ln - 0x80) as usize;
                                    if buf.len() < 3 + plen {
                                        break;
                                    }
                                    let payload = buf[3..3 + plen].to_vec();
                                    buf.drain(..3 + plen);
                                    regs.lock().unwrap().insert(reg, payload);
                                    let _ = sock.write_all(&[b'R', ACK, 0xFF]);
                                }
                                _ => {
                                    buf.drain(..1);
                                }
                            }
                        }
                    }
                });
            }
        });
        port
    }

    fn wait_for<F: Fn(&Evt) -> bool>(rx: &Receiver<Evt>, pred: F, secs: u64) -> Option<Evt> {
        let deadline = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(e) => {
                    if pred(&e) {
                        return Some(e);
                    }
                }
                Err(_) => continue,
            }
        }
        None
    }

    #[test]
    fn worker_connect_set_and_release() {
        let port = spawn_mock();
        let ctx = egui::Context::default();
        let handle = spawn("127.0.0.1".into(), port, ctx);

        // connect + first state arrives (volume 42)
        let _ = handle.tx.send(Cmd::Connect);
        let st = wait_for(&handle.rx, |e| matches!(e, Evt::State(_)), 5);
        let Some(Evt::State(st)) = st else {
            panic!("no initial state");
        };
        assert_eq!(st.volume, 42);
        assert_eq!(st.input, Input::Wifi);

        // set volume, then the loop polls again and reports the new value
        let _ = handle.tx.send(Cmd::SetVolume(60));
        let ok = wait_for(
            &handle.rx,
            |e| matches!(e, Evt::State(s) if s.volume == 60),
            5,
        );
        assert!(ok.is_some(), "volume 60 never reported back");

        // release closes the socket and reports Released
        let _ = handle.tx.send(Cmd::Release);
        let rel = wait_for(&handle.rx, |e| matches!(e, Evt::Link(LinkState::Released)), 3);
        assert!(rel.is_some(), "release event missing");

        let _ = handle.tx.send(Cmd::Quit);
    }
}
