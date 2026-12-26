//! KEF LSX (gen 1) control protocol, TCP port 50001.
//!
//! Wire format (reverse-engineered, see `docs/ROADMAP.md` in the repo root):
//! - request GET: `'G' reg 0x80`
//! - request SET: `'S' reg (0x80+len) payload...`
//! - reply data:  `'R' reg (0x80+len) payload... crc8`
//! - terminal:    `'R' 0x11 0xff` ack | `'R' 0x12 0xff` unsupported | `'R' 0x13 0xff` command ack
//! - SET never echoes the new value -> always read back.
//!
//! The speaker's control server is effectively single-session: one socket at a
//! time, and it stops listening for a while after a client goes away. Keep one
//! connection, never hammer connect/disconnect, and release it when idle.

use std::fmt;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- registers
pub const REG_MODULE_VERSION: u8 = 0x10;
pub const REG_MODEL: u8 = 0x17;
pub const REG_DEVICE_NAME: u8 = 0x20;
pub const REG_VOLUME: u8 = 0x25;
pub const REG_DSP_MODE: u8 = 0x27;
pub const REG_DESK_DB: u8 = 0x28;
pub const REG_WALL_DB: u8 = 0x29;
pub const REG_TREBLE_DB: u8 = 0x2A;
pub const REG_HIGH_PASS: u8 = 0x2B;
pub const REG_SUB_LOWPASS: u8 = 0x2C;
pub const REG_SUB_GAIN: u8 = 0x2D;
pub const REG_SOURCE: u8 = 0x30;
pub const REG_TRANSPORT: u8 = 0x31;

pub const ACK: u8 = 0x11;
pub const UNSUPPORTED: u8 = 0x12;
pub const CMD_ACK: u8 = 0x13;

pub const DEFAULT_PORT: u16 = 50001;

/// Desk/Wall EQ steps: -6.0 ..= 0.0 in 0.5 dB steps (index + 128 on the wire).
pub const EQ_STEPS: usize = 13;

// ---------------------------------------------------------------- errors
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtoError(pub String);

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ProtoError {}

impl From<std::io::Error> for ProtoError {
    fn from(e: std::io::Error) -> Self {
        ProtoError(e.to_string())
    }
}

// ---------------------------------------------------------------- enums
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Wifi,
    Optical,
    Aux,
    Usb,
    Bluetooth,
    Unknown(u8),
}

impl Input {
    pub const ALL: [Input; 5] = [
        Input::Wifi,
        Input::Optical,
        Input::Aux,
        Input::Usb,
        Input::Bluetooth,
    ];

    pub fn from_code(c: u8) -> Input {
        match c {
            0x02 => Input::Wifi,
            0x09 | 0x0F => Input::Bluetooth,
            0x0A => Input::Aux,
            0x0B => Input::Optical,
            0x0C => Input::Usb,
            o => Input::Unknown(o),
        }
    }

    pub fn code(self) -> Option<u8> {
        match self {
            Input::Wifi => Some(0x02),
            Input::Bluetooth => Some(0x09),
            Input::Aux => Some(0x0A),
            Input::Optical => Some(0x0B),
            Input::Usb => Some(0x0C),
            Input::Unknown(_) => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Input::Wifi => "Wi-Fi",
            Input::Optical => "Optical",
            Input::Aux => "Aux",
            Input::Usb => "USB",
            Input::Bluetooth => "Bluetooth",
            Input::Unknown(_) => "Unknown",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqField {
    Desk,
    Wall,
}

impl EqField {
    pub fn reg(self) -> u8 {
        match self {
            EqField::Desk => REG_DESK_DB,
            EqField::Wall => REG_WALL_DB,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            EqField::Desk => "Desk",
            EqField::Wall => "Wall",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransportAction {
    PlayPause,
    Next,
    Prev,
}

impl TransportAction {
    pub fn code(self) -> u8 {
        match self {
            TransportAction::PlayPause => 0x81,
            TransportAction::Next => 0x82,
            TransportAction::Prev => 0x83,
        }
    }
}

// ---------------------------------------------------------------- state
#[derive(Clone, Debug, PartialEq)]
pub struct SpeakerState {
    pub volume: u8,
    pub muted: bool,
    pub power_off: bool,
    pub inverted: bool,
    /// 20, 60 or 0 (= never)
    pub standby_minutes: u8,
    pub input: Input,
    pub source_raw: u8,
    pub transport_state: Option<u8>,
    pub desk_db: Option<f32>,
    pub wall_db: Option<f32>,
}

impl Default for SpeakerState {
    fn default() -> Self {
        SpeakerState {
            volume: 0,
            muted: false,
            power_off: true,
            inverted: false,
            standby_minutes: 60,
            input: Input::Wifi,
            source_raw: 0,
            transport_state: None,
            desk_db: None,
            wall_db: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpeakerInfo {
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub device_name: Option<String>,
}

// ---------------------------------------------------------------- encoding
pub fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
}

pub fn decode_volume(raw: &[u8]) -> Option<(u8, bool)> {
    raw.first().map(|&b| (b & 0x7F, b & 0x80 != 0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceDecoded {
    pub power_off: bool,
    pub inverted: bool,
    pub standby_minutes: u8,
    pub input: Input,
    pub raw: u8,
}

pub fn standby_from_bits(bits: u8) -> u8 {
    match bits & 0x3 {
        0 => 20,
        1 => 60,
        _ => 0,
    }
}

pub fn standby_bits(minutes: u8) -> Option<u8> {
    match minutes {
        20 => Some(0),
        60 => Some(1),
        0 => Some(2),
        _ => None,
    }
}

pub fn decode_source(raw: &[u8]) -> Option<SourceDecoded> {
    raw.first().map(|&b| SourceDecoded {
        power_off: b & 0x80 != 0,
        inverted: b & 0x40 != 0,
        standby_minutes: standby_from_bits((b >> 4) & 0x3),
        input: Input::from_code(b & 0x0F),
        raw: b,
    })
}

pub fn db_from_index(idx: i32) -> f32 {
    let idx = idx.clamp(0, EQ_STEPS as i32 - 1);
    -6.0 + 0.5 * idx as f32
}

pub fn decode_db(raw: &[u8]) -> Option<f32> {
    let v = *raw.first()?;
    if v == 0xFF {
        return None;
    }
    let idx = v as i32 - 128;
    if !(0..EQ_STEPS as i32).contains(&idx) {
        return None;
    }
    Some(db_from_index(idx))
}

pub fn encode_db(db: f32) -> u8 {
    let idx = ((db.clamp(-6.0, 0.0) + 6.0) / 0.5).round() as i32;
    let idx = idx.clamp(0, EQ_STEPS as i32 - 1);
    128 + idx as u8
}

pub fn parse_text(raw: &[u8]) -> String {
    let mut end = raw.len();
    while end > 0 && raw[end - 1] == 0 {
        end -= 1;
    }
    String::from_utf8_lossy(&raw[..end]).trim().to_string()
}

/// Extract `<tag>...</tag>` from a text payload, or return the whole text.
pub fn xml_value(raw: &[u8], tag: &str) -> String {
    let txt = parse_text(raw);
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    if let (Some(a), Some(b)) = (txt.find(&open), txt.find(&close)) {
        if b > a {
            return txt[a + open.len()..b].trim().to_string();
        }
    }
    txt
}

// ---------------------------------------------------------------- framing
/// Split a byte stream into `(reg, payload)` frames; consumed bytes are removed
/// from `buf`, a trailing partial frame stays for the next call.
pub fn parse_frames(buf: &mut Vec<u8>) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    let n = buf.len();
    while i < n {
        if buf[i] != b'R' {
            i += 1; // resync: skip junk
            continue;
        }
        if i + 3 > n {
            break;
        }
        let reg = buf[i + 1];
        let ln = buf[i + 2];
        if ln == 0xFF {
            out.push((reg, Vec::new()));
            i += 3;
            continue;
        }
        if ln < 0x80 {
            i += 1; // not a length byte -> resync
            continue;
        }
        let plen = (ln - 0x80) as usize;
        let total = 3 + plen + 1; // header + payload + crc
        if i + total > n {
            break;
        }
        out.push((reg, buf[i + 3..i + 3 + plen].to_vec()));
        i += total;
    }
    buf.drain(..i);
    out
}

// ---------------------------------------------------------------- client
/// One persistent TCP session to the speaker's control server.
pub struct SpeakerClient {
    host: String,
    port: u16,
    stream: Option<TcpStream>,
    rx: Vec<u8>,
    last_io: Option<Instant>,
    backoff_until: Option<Instant>,
    connected_since: Option<Instant>,
    pub last_error: Option<String>,
}

impl SpeakerClient {
    pub fn new(host: &str, port: u16) -> Self {
        SpeakerClient {
            host: host.to_string(),
            port,
            stream: None,
            rx: Vec::new(),
            last_io: None,
            backoff_until: None,
            connected_since: None,
            last_error: None,
        }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn is_connected(&self) -> bool {
        self.stream.is_some()
    }

    pub fn idle_seconds(&self) -> f64 {
        self.last_io
            .map(|t| t.elapsed().as_secs_f64())
            .unwrap_or(1e9)
    }

    pub fn connected_seconds(&self) -> Option<f64> {
        self.connected_since.map(|t| t.elapsed().as_secs_f64())
    }

    pub fn close(&mut self) {
        if let Some(s) = self.stream.take() {
            let _ = s.shutdown(Shutdown::Both);
        }
        self.rx.clear();
        self.connected_since = None;
    }

    fn reset(&mut self, err: &str) {
        self.last_error = Some(err.to_string());
        if let Some(s) = self.stream.take() {
            let _ = s.shutdown(Shutdown::Both);
        }
        self.rx.clear();
        self.connected_since = None;
        // do not reconnect instantly: the speaker's server dislikes quick reconnect loops
        self.backoff_until = Some(Instant::now() + Duration::from_millis(600));
    }

    fn connect(&mut self) -> Result<(), ProtoError> {
        if let Some(t) = self.backoff_until {
            if Instant::now() < t {
                return Err(ProtoError(
                    self.last_error
                        .clone()
                        .unwrap_or_else(|| "backing off".to_string()),
                ));
            }
        }
        let addr = (self.host.as_str(), self.port)
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| ProtoError(format!("cannot resolve {}", self.host)))?;
        match TcpStream::connect_timeout(&addr, Duration::from_secs(3)) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                let _ = s.set_read_timeout(Some(Duration::from_millis(2000)));
                self.stream = Some(s);
                self.rx.clear();
                self.connected_since = Some(Instant::now());
                self.last_io = Some(Instant::now());
                self.last_error = None;
                self.backoff_until = None;
                self.drain();
                Ok(())
            }
            Err(e) => {
                let msg = format!("cannot reach {}:{} ({})", self.host, self.port, e);
                self.last_error = Some(msg.clone());
                self.backoff_until = Some(Instant::now() + Duration::from_secs(2));
                Err(ProtoError(msg))
            }
        }
    }

    /// Discard any bytes already sitting in the socket (stale replies).
    fn drain(&mut self) {
        let Some(s) = self.stream.take() else {
            return;
        };
        let _ = s.set_nonblocking(true);
        let mut tmp = [0u8; 512];
        for _ in 0..16 {
            match (&s).read(&mut tmp) {
                Ok(0) => break,
                Ok(_) => continue,
                Err(_) => break,
            }
        }
        let _ = s.set_nonblocking(false);
        let _ = s.set_read_timeout(Some(Duration::from_millis(2000)));
        self.stream = Some(s);
        self.rx.clear();
    }

    fn exchange(
        &mut self,
        msg: &[u8],
        want: &dyn Fn(u8) -> bool,
    ) -> Result<(u8, Vec<u8>), ProtoError> {
        if self.stream.is_none() {
            self.connect()?;
        }
        let send_res = self
            .stream
            .as_mut()
            .expect("connected")
            .write_all(msg);
        if let Err(e) = send_res {
            self.reset(&format!("send failed: {e}"));
            return Err(ProtoError(format!("send failed: {e}")));
        }
        let deadline = Instant::now() + Duration::from_millis(2500);
        loop {
            let frames = parse_frames(&mut self.rx);
            for (reg, payload) in frames {
                if want(reg) {
                    self.last_io = Some(Instant::now());
                    return Ok((reg, payload));
                }
            }
            let now = Instant::now();
            if now >= deadline {
                self.reset("timeout waiting for reply");
                return Err(ProtoError("timeout waiting for reply".to_string()));
            }
            let remaining = deadline - now;
            let mut tmp = [0u8; 1024];
            let read_res = {
                let s = self.stream.as_mut().expect("connected");
                let _ = s.set_read_timeout(Some(remaining.max(Duration::from_millis(50))));
                s.read(&mut tmp)
            };
            match read_res {
                Ok(0) => {
                    self.reset("speaker closed the connection");
                    return Err(ProtoError("speaker closed the connection".to_string()));
                }
                Ok(n) => {
                    self.rx.extend_from_slice(&tmp[..n]);
                    self.last_io = Some(Instant::now());
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut =>
                {
                    if Instant::now() >= deadline {
                        self.reset("timeout waiting for reply");
                        return Err(ProtoError("timeout waiting for reply".to_string()));
                    }
                }
                Err(e) => {
                    self.reset(&format!("recv failed: {e}"));
                    return Err(ProtoError(format!("recv failed: {e}")));
                }
            }
        }
    }

    pub fn get(&mut self, reg: u8) -> Result<Vec<u8>, ProtoError> {
        let (r, payload) = self.exchange(&[0x47, reg, 0x80], &|r| {
            r == reg || r == ACK || r == UNSUPPORTED || r == CMD_ACK
        })?;
        if r == UNSUPPORTED {
            return Err(ProtoError(format!("register 0x{reg:02x} unsupported")));
        }
        Ok(payload)
    }

    pub fn set(&mut self, reg: u8, payload: &[u8]) -> Result<(), ProtoError> {
        let mut msg = Vec::with_capacity(3 + payload.len());
        msg.push(0x53);
        msg.push(reg);
        msg.push(0x80 + payload.len() as u8);
        msg.extend_from_slice(payload);
        let (r, _) = self.exchange(&msg, &|r| r == ACK || r == UNSUPPORTED || r == CMD_ACK)?;
        if r == UNSUPPORTED {
            return Err(ProtoError(format!(
                "register 0x{reg:02x} write not supported"
            )));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- service
/// High-level operations with readback verification and the firmware-bug workaround.
pub struct KefService {
    pub client: SpeakerClient,
    info_cache: Option<(Instant, SpeakerInfo)>,
}

impl KefService {
    pub fn new(host: &str, port: u16) -> Self {
        KefService {
            client: SpeakerClient::new(host, port),
            info_cache: None,
        }
    }

    pub fn invalidate_info(&mut self) {
        self.info_cache = None;
    }

    pub fn read_state(&mut self) -> Result<SpeakerState, ProtoError> {
        let vol = self.client.get(REG_VOLUME)?;
        let (volume, muted) =
            decode_volume(&vol).ok_or_else(|| ProtoError("bad volume reply".to_string()))?;
        let src_raw = self.client.get(REG_SOURCE)?;
        let src =
            decode_source(&src_raw).ok_or_else(|| ProtoError("bad source reply".to_string()))?;
        let transport_state = match self.client.get(REG_TRANSPORT) {
            Ok(tr) => tr.first().copied(),
            Err(_) => None,
        };
        let desk_db = match self.client.get(REG_DESK_DB) {
            Ok(raw) => decode_db(&raw),
            Err(_) => None,
        };
        let wall_db = match self.client.get(REG_WALL_DB) {
            Ok(raw) => decode_db(&raw),
            Err(_) => None,
        };
        Ok(SpeakerState {
            volume,
            muted,
            power_off: src.power_off,
            inverted: src.inverted,
            standby_minutes: src.standby_minutes,
            input: src.input,
            source_raw: src.raw,
            transport_state,
            desk_db,
            wall_db,
        })
    }

    pub fn read_info(&mut self) -> SpeakerInfo {
        if let Some((at, info)) = &self.info_cache {
            if at.elapsed() < Duration::from_secs(30) {
                return info.clone();
            }
        }
        let mut info = SpeakerInfo::default();
        if let Ok(raw) = self.client.get(REG_MODEL) {
            info.model = Some(xml_value(&raw, "Model"));
        }
        if let Ok(raw) = self.client.get(REG_MODULE_VERSION) {
            let x = xml_value(&raw, "system");
            info.firmware = Some(if x.is_empty() { parse_text(&raw) } else { x });
        }
        if let Ok(raw) = self.client.get(REG_DEVICE_NAME) {
            info.device_name = Some(parse_text(&raw));
        }
        if info.model.is_some() || info.firmware.is_some() || info.device_name.is_some() {
            self.info_cache = Some((Instant::now(), info.clone()));
        }
        info
    }

    pub fn set_volume(&mut self, level: u8) -> Result<(), ProtoError> {
        let level = level.min(100);
        self.client.set(REG_VOLUME, &[level])?;
        let back = decode_volume(&self.client.get(REG_VOLUME)?);
        match back {
            Some((v, _)) if v == level => Ok(()),
            other => Err(ProtoError(format!(
                "volume readback mismatch: wanted {level}, got {:?}",
                other.map(|(v, _)| v)
            ))),
        }
    }

    pub fn set_mute(&mut self, muted: bool) -> Result<(), ProtoError> {
        let vol = self.client.get(REG_VOLUME)?;
        let (level, _) =
            decode_volume(&vol).ok_or_else(|| ProtoError("bad volume reply".to_string()))?;
        self.client
            .set(REG_VOLUME, &[level | if muted { 0x80 } else { 0 }])?;
        let back = decode_volume(&self.client.get(REG_VOLUME)?);
        match back {
            Some((_, m)) if m == muted => Ok(()),
            _ => Err(ProtoError("mute readback mismatch".to_string())),
        }
    }

    pub fn toggle_mute(&mut self) -> Result<(), ProtoError> {
        let vol = self.client.get(REG_VOLUME)?;
        let (_, muted) =
            decode_volume(&vol).ok_or_else(|| ProtoError("bad volume reply".to_string()))?;
        self.set_mute(!muted)
    }

    pub fn set_input(&mut self, input: Input) -> Result<(), ProtoError> {
        let code = input
            .code()
            .ok_or_else(|| ProtoError("unknown input".to_string()))?;
        let raw = self.client.get(REG_SOURCE)?;
        let src =
            decode_source(&raw).ok_or_else(|| ProtoError("bad source reply".to_string()))?;
        let b = ((src.raw & !0x0F) | code) & !0x80; // selecting an input powers on
        self.client.set(REG_SOURCE, &[b])?;
        let back_raw = self.client.get(REG_SOURCE)?;
        let back = decode_source(&back_raw)
            .ok_or_else(|| ProtoError("bad source reply".to_string()))?;
        if back.input != input {
            return Err(ProtoError(format!(
                "input readback mismatch: wanted {}, got {}",
                input.label(),
                back.input.label()
            )));
        }
        Ok(())
    }

    pub fn set_power(&mut self, on: bool) -> Result<(), ProtoError> {
        let raw = self.client.get(REG_SOURCE)?;
        let src =
            decode_source(&raw).ok_or_else(|| ProtoError("bad source reply".to_string()))?;
        let mut b = src.raw;
        if on {
            b &= !0x80;
            self.client.set(REG_SOURCE, &[b])?;
        } else {
            // firmware bug: powering off while standby == 20 min wedges the control
            // server -> always move standby to 60 min first
            if (b >> 4) & 0x3 == 0 {
                b = (b & !0x30) | (1 << 4);
                self.client.set(REG_SOURCE, &[b])?;
            }
            b |= 0x80;
            self.client.set(REG_SOURCE, &[b])?;
        }
        Ok(())
    }

    pub fn set_standby(&mut self, minutes: u8) -> Result<(), ProtoError> {
        let bits = standby_bits(minutes)
            .ok_or_else(|| ProtoError("standby must be 20, 60 or 0 (never)".to_string()))?;
        let raw = self.client.get(REG_SOURCE)?;
        let src =
            decode_source(&raw).ok_or_else(|| ProtoError("bad source reply".to_string()))?;
        let b = (src.raw & !0x30) | (bits << 4);
        self.client.set(REG_SOURCE, &[b])?;
        let back = decode_source(&self.client.get(REG_SOURCE)?);
        match back {
            Some(s) if s.standby_minutes == minutes => Ok(()),
            _ => Err(ProtoError("standby readback mismatch".to_string())),
        }
    }

    pub fn set_orientation(&mut self, inverted: bool) -> Result<(), ProtoError> {
        let raw = self.client.get(REG_SOURCE)?;
        let src =
            decode_source(&raw).ok_or_else(|| ProtoError("bad source reply".to_string()))?;
        let b = if inverted {
            src.raw | 0x40
        } else {
            src.raw & !0x40
        };
        self.client.set(REG_SOURCE, &[b])?;
        Ok(())
    }

    pub fn set_eq(&mut self, field: EqField, db: f32) -> Result<(), ProtoError> {
        let reg = field.reg();
        let cur = self.client.get(reg)?;
        if cur.first() == Some(&0xFF) {
            return Err(ProtoError(format!(
                "{} EQ is not currently exposed by the speaker",
                field.label()
            )));
        }
        self.client.set(reg, &[encode_db(db)])?;
        Ok(())
    }

    pub fn transport(&mut self, action: TransportAction) -> Result<(), ProtoError> {
        self.client.set(REG_TRANSPORT, &[action.code()])
    }
}

// ---------------------------------------------------------------- tests
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    fn spawn_mock() -> (u16, Arc<Mutex<HashMap<u8, Vec<u8>>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let regs: Arc<Mutex<HashMap<u8, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
        let regs_bg = regs.clone();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf: Vec<u8> = Vec::new();
            let mut tmp = [0u8; 512];
            loop {
                let n = match sock.read(&mut tmp) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                buf.extend_from_slice(&tmp[..n]);
                loop {
                    if buf.len() < 3 {
                        break;
                    }
                    match buf[0] {
                        b'G' => {
                            let reg = buf[1];
                            buf.drain(..3);
                            let regs = regs_bg.lock().unwrap();
                            match regs.get(&reg) {
                                Some(p) => {
                                    let mut out = vec![b'R', reg, 0x80 + p.len() as u8];
                                    out.extend_from_slice(p);
                                    out.push(crc8(p));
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
                            regs_bg.lock().unwrap().insert(reg, payload);
                            let _ = sock.write_all(&[b'R', ACK, 0xFF]);
                        }
                        _ => {
                            buf.drain(..1);
                        }
                    }
                }
            }
        });
        (port, regs)
    }

    #[test]
    fn crc8_check_value() {
        assert_eq!(crc8(b"123456789"), 0xF4);
    }

    #[test]
    fn frames_split_and_resync() {
        let mut buf = vec![0x00, 0xAA]; // junk
        buf.extend_from_slice(&[b'R', 0x25, 0x81, 0x2A, 0x00]); // volume 42 + crc
        buf.extend_from_slice(&[b'R', 0x11, 0xFF]); // ack
        buf.extend_from_slice(&[b'R', 0x30, 0x82, 0x11, 0x22]); // partial: needs 1 more payload + crc
        let frames = parse_frames(&mut buf);
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0], (0x25, vec![0x2A]));
        assert_eq!(frames[1], (0x11, vec![]));
        assert_eq!(buf, vec![b'R', 0x30, 0x82, 0x11, 0x22]);
        buf.extend_from_slice(&[0x33, 0x00]);
        let frames = parse_frames(&mut buf);
        assert_eq!(frames, vec![(0x30, vec![0x11, 0x22])]);
        assert!(buf.is_empty());
    }

    #[test]
    fn codecs_roundtrip() {
        assert_eq!(decode_volume(&[42]), Some((42, false)));
        assert_eq!(decode_volume(&[0x80 | 55]), Some((55, true)));
        for i in 0..EQ_STEPS {
            let db = -6.0 + 0.5 * i as f32;
            assert_eq!(decode_db(&[encode_db(db)]), Some(db));
        }
        assert_eq!(decode_db(&[0xFF]), None);
        let b = (1u8 << 4) | 0x0B; // standby 60, optical, on
        let s = decode_source(&[b]).unwrap();
        assert_eq!(s.standby_minutes, 60);
        assert_eq!(s.input, Input::Optical);
        assert!(!s.power_off);
        assert_eq!(Input::from_code(0x0F), Input::Bluetooth);
        assert_eq!(xml_value(b"\0<Model>SP3994</Model>\0", "Model"), "SP3994");
    }

    #[test]
    fn service_against_mock() {
        let (port, regs) = spawn_mock();
        {
            let mut r = regs.lock().unwrap();
            r.insert(REG_VOLUME, vec![42]);
            r.insert(REG_SOURCE, vec![0x12]); // standby 60, wifi, on
            r.insert(REG_DESK_DB, vec![encode_db(-3.0)]);
            r.insert(REG_WALL_DB, vec![0xFF]); // not exposed
            r.insert(REG_MODEL, b"<Model>SP3994</Model>".to_vec());
            r.insert(REG_DEVICE_NAME, b"KEF LSX\0".to_vec());
        }
        let mut svc = KefService::new("127.0.0.1", port);

        let st = svc.read_state().unwrap();
        assert_eq!(st.volume, 42);
        assert!(!st.muted);
        assert!(!st.power_off);
        assert_eq!(st.standby_minutes, 60);
        assert_eq!(st.input, Input::Wifi);
        assert_eq!(st.desk_db, Some(-3.0));
        assert_eq!(st.wall_db, None);
        assert_eq!(st.transport_state, None);

        let info = svc.read_info();
        assert_eq!(info.model.as_deref(), Some("SP3994"));
        assert_eq!(info.device_name.as_deref(), Some("KEF LSX"));
        assert_eq!(info.firmware, None);

        svc.set_volume(77).unwrap();
        assert_eq!(regs.lock().unwrap()[&REG_VOLUME], vec![77]);
        assert!(svc.set_volume(150).is_ok()); // clamped to 100
        assert_eq!(regs.lock().unwrap()[&REG_VOLUME], vec![100]);

        svc.set_mute(true).unwrap();
        assert_eq!(regs.lock().unwrap()[&REG_VOLUME], vec![0x80 | 100]);
        svc.toggle_mute().unwrap();
        assert_eq!(regs.lock().unwrap()[&REG_VOLUME], vec![100]);

        svc.set_input(Input::Optical).unwrap();
        assert_eq!(regs.lock().unwrap()[&REG_SOURCE], vec![0x1B]);

        svc.set_eq(EqField::Desk, -1.5).unwrap();
        assert_eq!(regs.lock().unwrap()[&REG_DESK_DB], vec![encode_db(-1.5)]);
        assert!(svc.set_eq(EqField::Wall, -6.0).is_err()); // 0xFF = not exposed

        svc.set_standby(20).unwrap();
        assert_eq!(regs.lock().unwrap()[&REG_SOURCE][0] & 0x30, 0x00);

        // power off from standby=20 must first bump standby to 60 (firmware bug)
        svc.set_power(false).unwrap();
        let raw = regs.lock().unwrap()[&REG_SOURCE][0];
        assert!(raw & 0x80 != 0, "power bit set");
        assert_eq!((raw >> 4) & 0x3, 1, "standby bumped to 60 min");

        svc.set_orientation(true).unwrap();
        assert!(regs.lock().unwrap()[&REG_SOURCE][0] & 0x40 != 0);

        svc.transport(TransportAction::PlayPause).unwrap();
        assert_eq!(regs.lock().unwrap()[&REG_TRANSPORT], vec![0x81]);

        let st = svc.read_state().unwrap();
        assert!(st.power_off);
        assert_eq!(st.standby_minutes, 60);
        assert_eq!(st.input, Input::Optical);
        assert!(st.inverted);
    }
}
