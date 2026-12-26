use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Button, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Frame,
    Label, Layout, Margin, Pos2, Rect, RichText, Sense, Shape, Slider, Stroke, StrokeKind, Ui,
    Vec2,
};
use kef_protocol::*;

use crate::theme::*;
use crate::worker::{self, Cmd, Evt, LinkState};

const DEFAULT_HOST: &str = "192.168.1.101";

const NOTES: [&str; 4] = [
    "Talks directly to the speaker on TCP 50001 - no server, no internet, no NAS.",
    "The speaker accepts one controller at a time. lsxctl releases the link 15 s after your last action so the phone app and the remote still work.",
    "Treble trim, bass extension and subwoofer settings are not exposed on TCP 50001 - the stock KEF app still sets those.",
    "Standby 20 min is bumped to 60 min before a power-off: the stock firmware wedges its control server otherwise.",
];

pub struct App {
    tx: Sender<Cmd>,
    rx: Receiver<Evt>,
    link: LinkState,
    state: Option<SpeakerState>,
    info: Option<SpeakerInfo>,
    flash: Option<(String, Instant)>,
    cfg_host: String,
    cfg_port: u16,
    settings_open: bool,
    host_edit: String,
    port_edit: String,
    vol_preview: Option<(u8, Instant)>,
    desk_edit: Option<(f32, Instant)>,
    wall_edit: Option<(f32, Instant)>,
    started: Instant,
    shot_path: Option<String>,
    shot_requested: bool,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Quit);
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        crate::theme::apply(&cc.egui_ctx);
        let (host, port) = load_config();
        let handle = worker::spawn(host.clone(), port, cc.egui_ctx.clone());
        let _ = handle.tx.send(Cmd::Connect);
        let settings_open = std::env::var("LSXCTL_SHOT_SETTINGS")
            .map(|v| v == "1")
            .unwrap_or(false);
        App {
            tx: handle.tx,
            rx: handle.rx,
            link: LinkState::Connecting,
            state: None,
            info: None,
            flash: None,
            host_edit: host.clone(),
            port_edit: port.to_string(),
            cfg_host: host,
            cfg_port: port,
            settings_open,
            vol_preview: None,
            desk_edit: None,
            wall_edit: None,
            started: Instant::now(),
            shot_path: std::env::var("LSXCTL_SHOT").ok(),
            shot_requested: false,
        }
    }

    fn online(&self) -> bool {
        matches!(self.link, LinkState::Online)
    }

    fn can_control(&self) -> bool {
        self.online() && self.state.as_ref().map(|s| !s.power_off).unwrap_or(false)
    }

    fn shown_volume(&self) -> u8 {
        if let Some((v, at)) = self.vol_preview {
            if at.elapsed() < Duration::from_millis(1500) {
                return v;
            }
        }
        self.state.as_ref().map(|s| s.volume).unwrap_or(0)
    }

    fn set_volume_ui(&mut self, v: u8) {
        let v = v.min(100);
        self.vol_preview = Some((v, Instant::now()));
        let _ = self.tx.send(Cmd::SetVolume(v));
    }

    fn nudge_volume(&mut self, d: i32) {
        let cur = self.shown_volume() as i32;
        let nv = (cur + d).clamp(0, 100) as u8;
        if nv as i32 != cur {
            self.set_volume_ui(nv);
        }
    }

    fn drain_events(&mut self) {
        loop {
            match self.rx.try_recv() {
                Ok(Evt::Link(l)) => self.link = l,
                Ok(Evt::State(st)) => {
                    if let Some((pv, _)) = self.vol_preview {
                        if pv == st.volume {
                            self.vol_preview = None;
                        }
                    }
                    if let Some((dv, _)) = self.desk_edit {
                        if st.desk_db.map(|x| (x - dv).abs() < 0.01).unwrap_or(true) {
                            self.desk_edit = None;
                        }
                    }
                    if let Some((wv, _)) = self.wall_edit {
                        if st.wall_db.map(|x| (x - wv).abs() < 0.01).unwrap_or(true) {
                            self.wall_edit = None;
                        }
                    }
                    self.state = Some(st);
                }
                Ok(Evt::Info(i)) => self.info = Some(i),
                Ok(Evt::Error(e)) => self.flash = Some((e, Instant::now())),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        // drop stale optimistic overrides
        if let Some((_, at)) = self.vol_preview {
            if at.elapsed() > Duration::from_millis(1600) {
                self.vol_preview = None;
            }
        }
        if let Some((_, at)) = self.desk_edit {
            if at.elapsed() > Duration::from_secs(3) {
                self.desk_edit = None;
            }
        }
        if let Some((_, at)) = self.wall_edit {
            if at.elapsed() > Duration::from_secs(3) {
                self.wall_edit = None;
            }
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context) {
        if self.settings_open || ctx.egui_wants_keyboard_input() {
            return;
        }
        let (up, down, m) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::M),
            )
        });
        if !self.online() {
            return;
        }
        let power_off = self.state.as_ref().map(|s| s.power_off).unwrap_or(true);
        if up || down {
            if !power_off {
                self.nudge_volume(if up { 1 } else { -1 });
            }
        }
        if m {
            let _ = self.tx.send(Cmd::ToggleMute);
        }
    }

    // ------------------------------------------------------------ pieces
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, CornerRadius::same(11), CARD_HI);
            p.rect_filled(
                Rect::from_min_max(rect.min + Vec2::new(15.0, 9.0), rect.max - Vec2::new(15.0, 9.0)),
                CornerRadius::same(3),
                ACCENT,
            );
            ui.add_space(2.0);
            ui.vertical(|ui| {
                ui.add(Label::new(RichText::new("KEF LSX").size(20.0).color(TEXT)));
                let sub = self
                    .info
                    .as_ref()
                    .and_then(|i| i.device_name.clone())
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "control".to_string());
                ui.add(Label::new(RichText::new(sub).size(12.0).color(MUTED)));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let power_off = self.state.as_ref().map(|s| s.power_off).unwrap_or(true);
                let online = self.online();
                let label = if power_off { "Power on" } else { "Standby" };
                let (fill, stroke, col) = if power_off {
                    (ACCENT, Stroke::new(1.0, ACCENT), BG)
                } else {
                    (CARD_HI, Stroke::new(1.0, BORDER), TEXT)
                };
                let btn = Button::new(RichText::new(label).size(14.0).color(col))
                    .fill(fill)
                    .stroke(stroke)
                    .min_size(Vec2::new(104.0, 36.0));
                if ui.add_enabled(online, btn).clicked() {
                    let _ = self.tx.send(Cmd::SetPower(power_off));
                }
                ui.add_space(6.0);
                let btn = Button::new(RichText::new("Settings").size(14.0))
                    .fill(CARD_HI)
                    .stroke(Stroke::new(1.0, BORDER))
                    .min_size(Vec2::new(88.0, 36.0));
                if ui.add(btn).clicked() {
                    self.host_edit = self.cfg_host.clone();
                    self.port_edit = self.cfg_port.to_string();
                    self.settings_open = true;
                }
                ui.add_space(10.0);
                self.status_pill(ui);
            });
        });
    }

    fn status_pill(&self, ui: &mut Ui) {
        let (dot, txt) = match &self.link {
            LinkState::Online => (GOOD, "Online"),
            LinkState::Connecting => (ACCENT, "Connecting"),
            LinkState::Released => (MUTED, "Idle"),
            LinkState::Offline(_) => (BAD, "Offline"),
        };
        Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0, BORDER))
            .corner_radius(CornerRadius::same(20))
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    // parent header layout is right-to-left: add label first so it sits on the right
                    ui.add(Label::new(RichText::new(txt).size(13.0).color(TEXT)));
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, dot);
                });
            });
    }

    fn left_column(&mut self, ui: &mut Ui) {
        // ---- volume
        card(ui, |ui| {
            section_label(ui, "VOLUME");
            self.volume_dial(ui);
            let muted = self.state.as_ref().map(|s| s.muted).unwrap_or(false);
            let can = self.can_control();
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                let (fill, stroke, col, label) = if muted {
                    (ACCENT_SOFT, Stroke::new(1.0, ACCENT), ACCENT_TEXT, "Unmute")
                } else {
                    (CARD_HI, Stroke::new(1.0, BORDER), TEXT, "Mute")
                };
                let btn = Button::new(RichText::new(label).size(14.0).color(col))
                    .fill(fill)
                    .stroke(stroke)
                    .min_size(Vec2::new(150.0, 36.0));
                if ui.add_enabled(can, btn).clicked() {
                    let _ = self.tx.send(Cmd::ToggleMute);
                }
            });
        });

        ui.add_space(12.0);

        // ---- sources
        card(ui, |ui| {
            section_label(ui, "SOURCE");
            let active = self.state.as_ref().map(|s| s.input);
            let online = self.online();
            let gap = 8.0;
            let bw = ((ui.available_width() - gap * 4.0) / 5.0).max(56.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for inp in Input::ALL {
                    if source_button(ui, inp, active == Some(inp), bw, online) {
                        let _ = self.tx.send(Cmd::SetInput(inp));
                    }
                }
            });
        });
    }

    fn volume_dial(&mut self, ui: &mut Ui) {
        let st = self.state.clone();
        let online = self.online();
        let power_off = st.as_ref().map(|s| s.power_off).unwrap_or(true);
        let muted = st.as_ref().map(|s| s.muted).unwrap_or(false);
        let interactive = online && st.is_some() && !power_off;
        let shown = self.shown_volume();

        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), 244.0),
            Sense::hover(),
        );
        let resp = ui.interact(
            rect,
            ui.scope_id().with("volume_dial"),
            if interactive {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            },
        );
        let painter = ui.painter_at(rect);
        let center = rect.center();
        let r_disc = 110.0f32;
        let r_arc = 93.0f32;

        painter.circle_filled(center, r_disc, CARD_DARK);
        painter.circle_stroke(center, r_disc, Stroke::new(1.0, Color32::from_rgb(35, 40, 48)));
        painter.add(Shape::line(
            arc_pts(center, r_arc, 0.0, 1.0),
            Stroke::new(10.0, TRACK),
        ));
        painter.circle_filled(angle_pos(center, r_arc, 0.0), 5.0, TRACK);
        painter.circle_filled(angle_pos(center, r_arc, 1.0), 5.0, TRACK);

        let t = shown as f32 / 100.0;
        if t > 0.004 {
            let col = if !interactive || muted { MUTED } else { ACCENT };
            painter.add(Shape::line(
                arc_pts(center, r_arc, 0.0, t),
                Stroke::new(10.0, col),
            ));
        }
        let kp = angle_pos(center, r_arc, t);
        painter.circle_filled(
            kp,
            11.0,
            if !interactive || muted { MUTED } else { TEXT },
        );
        painter.circle_filled(kp, 4.0, if !interactive || muted { CARD } else { ACCENT });

        if power_off {
            painter.text(
                center + Vec2::new(0.0, -4.0),
                Align2::CENTER_CENTER,
                "Standby",
                FontId::new(28.0, FontFamily::Proportional),
                MUTED,
            );
            painter.text(
                center + Vec2::new(0.0, 30.0),
                Align2::CENTER_CENTER,
                "press Power on",
                FontId::new(12.0, FontFamily::Proportional),
                DIM,
            );
        } else {
            painter.text(
                center + Vec2::new(0.0, -6.0),
                Align2::CENTER_CENTER,
                format!("{shown}"),
                FontId::new(56.0, FontFamily::Proportional),
                if online { TEXT } else { MUTED },
            );
            let (sub, col) = if !online {
                ("OFFLINE", BAD)
            } else if muted {
                ("MUTED", ACCENT)
            } else {
                ("", DIM)
            };
            painter.text(
                center + Vec2::new(0.0, 36.0),
                Align2::CENTER_CENTER,
                sub,
                FontId::new(11.5, FontFamily::Proportional),
                col,
            );
        }

        if interactive {
            if resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            }
            if let Some(pos) = resp.interact_pointer_pos() {
                if resp.is_pointer_button_down_on() || resp.clicked() {
                    let nv = value_from_pointer(center, pos);
                    if nv != shown {
                        self.set_volume_ui(nv);
                    }
                }
            }
            if resp.hovered() {
                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                if scroll > 1.0 {
                    self.nudge_volume(1);
                } else if scroll < -1.0 {
                    self.nudge_volume(-1);
                }
            }
        }
    }

    fn right_column(&mut self, ui: &mut Ui) {
        let st = self.state.clone();
        let can = self.can_control();

        // ---- playback
        card(ui, |ui| {
            section_label(ui, "PLAYBACK");
            let can_t = can && st.as_ref().map(|s| s.input == Input::Wifi).unwrap_or(false);
            let gap = 10.0;
            let bw = 58.0;
            let total = bw * 3.0 + gap * 2.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.add_space(((ui.available_width() - total) * 0.5).max(0.0));
                if transport_button(ui, TIcon::Prev, can_t) {
                    let _ = self.tx.send(Cmd::Transport(TransportAction::Prev));
                }
                if transport_button(ui, TIcon::PlayPause, can_t) {
                    let _ = self.tx.send(Cmd::Transport(TransportAction::PlayPause));
                }
                if transport_button(ui, TIcon::Next, can_t) {
                    let _ = self.tx.send(Cmd::Transport(TransportAction::Next));
                }
            });
            if !can_t && self.online() {
                if let Some(s) = &st {
                    ui.add_space(2.0);
                    let hint = if s.power_off {
                        "The speaker is in standby."
                    } else {
                        "Transport is only available on the Wi-Fi source."
                    };
                    ui.add(Label::new(RichText::new(hint).size(11.5).color(DIM)));
                }
            }
        });

        ui.add_space(12.0);

        // ---- sound
        card(ui, |ui| {
            section_label(ui, "SOUND");
            ui.add_space(2.0);

            // Desk
            let desk_state = st.as_ref().and_then(|s| s.desk_db);
            let desk_disp = pending_f32(&self.desk_edit).or(desk_state);
            match desk_disp {
                Some(v) => {
                    if let Some(nv) = eq_row(
                        ui,
                        "Desk",
                        "Presence region around 170 Hz (+/- 1 octave). Cut if voices sound boxy.",
                        v,
                        can,
                    ) {
                        self.desk_edit = Some((nv, Instant::now()));
                        let _ = self.tx.send(Cmd::SetEq(EqField::Desk, nv));
                    }
                }
                None => eq_unavailable(ui, "Desk"),
            }
            ui.add_space(2.0);

            // Wall
            let wall_state = st.as_ref().and_then(|s| s.wall_db);
            let wall_disp = pending_f32(&self.wall_edit).or(wall_state);
            match wall_disp {
                Some(v) => {
                    if let Some(nv) = eq_row(
                        ui,
                        "Wall",
                        "Everything below roughly 500 Hz. Cut for speakers close to a wall or corner.",
                        v,
                        can,
                    ) {
                        self.wall_edit = Some((nv, Instant::now()));
                        let _ = self.tx.send(Cmd::SetEq(EqField::Wall, nv));
                    }
                }
                None => eq_unavailable(ui, "Wall"),
            }

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(2.0);

            // standby
            section_label(ui, "AUTO STANDBY");
            let cur = st.as_ref().map(|s| s.standby_minutes);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (mins, label) in [(20u8, "20 min"), (60, "60 min"), (0, "Never")] {
                    let active = cur == Some(mins);
                    let (fill, stroke, col) = if active {
                        (ACCENT_SOFT, Stroke::new(1.0, ACCENT), ACCENT_TEXT)
                    } else {
                        (CARD_DARK, Stroke::new(1.0, BORDER), TEXT)
                    };
                    let btn = Button::new(RichText::new(label).size(13.0).color(col))
                        .fill(fill)
                        .stroke(stroke)
                        .min_size(Vec2::new(84.0, 34.0));
                    if ui.add_enabled(can, btn).clicked() {
                        let _ = self.tx.send(Cmd::SetStandby(mins));
                    }
                }
            });

            ui.add_space(4.0);
            let inv = st.as_ref().map(|s| s.inverted).unwrap_or(false);
            ui.horizontal(|ui| {
                ui.add(Label::new(
                    RichText::new("Invert left / right").size(13.5).color(TEXT),
                ));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if toggle(ui, inv, can) {
                        let _ = self.tx.send(Cmd::SetOrientation(!inv));
                    }
                });
            });
        });

        ui.add_space(12.0);

        // ---- device
        card(ui, |ui| {
            ui.horizontal(|ui| {
                section_label(ui, "DEVICE");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let btn = Button::new(RichText::new("Refresh").size(12.5))
                        .fill(CARD_DARK)
                        .stroke(Stroke::new(1.0, BORDER));
                    if ui.add(btn).clicked() {
                        let _ = self.tx.send(Cmd::Refresh);
                    }
                });
            });
            ui.add_space(2.0);
            let info = self.info.clone().unwrap_or_default();
            egui::Grid::new("device_grid")
                .num_columns(2)
                .spacing(Vec2::new(18.0, 6.0))
                .show(ui, |ui| {
                    info_row(ui, "Model", info.model.as_deref());
                    info_row(ui, "Firmware", info.firmware.as_deref());
                    info_row(ui, "Name", info.device_name.as_deref());
                });
        });
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.settings_open;
        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .default_width(460.0)
            .frame(
                Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| {
                section_label(ui, "SPEAKER ADDRESS");
                ui.horizontal(|ui| {
                    ui.add_sized(
                        Vec2::new(230.0, 32.0),
                        egui::TextEdit::singleline(&mut self.host_edit)
                            .hint_text(DEFAULT_HOST),
                    );
                    ui.add(Label::new(RichText::new("port").size(13.0).color(MUTED)));
                    ui.add_sized(
                        Vec2::new(80.0, 32.0),
                        egui::TextEdit::singleline(&mut self.port_edit).hint_text("50001"),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let save = Button::new(RichText::new("Save & connect").size(14.0).color(BG))
                        .fill(ACCENT)
                        .stroke(Stroke::new(1.0, ACCENT));
                    if ui.add(save).clicked() {
                        let host = self.host_edit.trim().to_string();
                        let port = self.port_edit.trim().parse::<u16>().unwrap_or(DEFAULT_PORT);
                        if !host.is_empty() {
                            self.cfg_host = host.clone();
                            self.cfg_port = port;
                            save_config(&host, port);
                            let _ = self.tx.send(Cmd::SetAddress(host, port));
                        }
                        self.settings_open = false;
                    }
                    let release = Button::new(RichText::new("Release link now").size(14.0))
                        .fill(CARD_HI)
                        .stroke(Stroke::new(1.0, BORDER));
                    if ui.add(release).clicked() {
                        let _ = self.tx.send(Cmd::Release);
                    }
                });
                ui.add_space(12.0);
                section_label(ui, "HOW IT BEHAVES");
                ui.add_space(2.0);
                for line in NOTES {
                    ui.add(Label::new(RichText::new(line).size(12.5).color(MUTED)).wrap());
                    ui.add_space(2.0);
                }
            });
        self.settings_open = open;
    }

    fn status_bar(&mut self, ui: &mut Ui) {
        egui::Panel::bottom("status")
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin {
                        left: 20,
                        right: 20,
                        top: 8,
                        bottom: 10,
                    }),
            )
            .show(ui, |ui| {
                let r = ui.max_rect();
                ui.painter().hline(
                    (r.left() - 20.0)..=(r.right() + 20.0),
                    r.top(),
                    Stroke::new(1.0, BORDER),
                );
                ui.horizontal(|ui| {
                    let flash_fresh = self
                        .flash
                        .as_ref()
                        .map(|(_, at)| at.elapsed() < Duration::from_secs(5))
                        .unwrap_or(false);
                    if flash_fresh {
                        let msg = self.flash.as_ref().map(|(m, _)| m.clone()).unwrap_or_default();
                        ui.add(Label::new(RichText::new(msg).size(12.5).color(BAD)));
                    } else {
                        match &self.link {
                            LinkState::Offline(_) => {
                                ui.add(Label::new(
                                    RichText::new(
                                        "Speaker offline - retrying once a second. Check power and Wi-Fi.",
                                    )
                                    .size(12.5)
                                    .color(BAD),
                                ));
                            }
                            LinkState::Online => {
                                ui.add(Label::new(
                                    RichText::new("Up / Down volume  -  M mute")
                                        .size(12.5)
                                        .color(DIM),
                                ));
                            }
                            LinkState::Connecting => {
                                ui.add(Label::new(
                                    RichText::new("Connecting...").size(12.5).color(DIM),
                                ));
                            }
                            LinkState::Released => {
                                ui.add(Label::new(
                                    RichText::new(
                                        "Idle - control link released. Touch anything to reconnect.",
                                    )
                                    .size(12.5)
                                    .color(DIM),
                                ));
                            }
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let link_txt = match &self.link {
                            LinkState::Online => "link online",
                            LinkState::Connecting => "connecting",
                            LinkState::Released => "idle / released",
                            LinkState::Offline(_) => "offline",
                        };
                        ui.add(Label::new(
                            RichText::new(format!(
                                "{}:{}  -  {}",
                                self.cfg_host, self.cfg_port, link_txt
                            ))
                            .size(12.0)
                            .color(DIM),
                        ));
                    });
                });
            });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.drain_events();
        self.handle_keys(&ctx);

        self.status_bar(ui);

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin {
                        left: 20,
                        right: 20,
                        top: 16,
                        bottom: 10,
                    }),
            )
            .show(ui, |ui| {
                self.header(ui);
                ui.add_space(12.0);
                let full = ui.available_width();
                let gap = 14.0;
                let left_w = ((full - gap) * 0.54).clamp(380.0, 560.0);
                let right_w = (full - gap - left_w).max(300.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(left_w);
                            self.left_column(ui);
                        },
                    );
                    ui.add_space(gap);
                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, 0.0),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_width(right_w);
                            self.right_column(ui);
                        },
                    );
                });
            });

        if self.settings_open {
            self.settings_window(&ctx);
        }

        // dev aid: LSXCTL_SHOT=/path/out.png saves one screenshot after 3 s and exits
        if let Some(path) = self.shot_path.clone() {
            if !self.shot_requested && self.started.elapsed() > Duration::from_millis(3000) {
                self.shot_requested = true;
                ctx.request_screenshot(move |image| {
                    save_png(&path, &image);
                    std::process::exit(0);
                });
            }
        }

        // status bar expiry, preview expiry, etc.
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

// ------------------------------------------------------------ widgets
fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add(ui);
        });
}

fn section_label(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).size(11.0).color(DIM)));
}

fn info_row(ui: &mut Ui, key: &str, val: Option<&str>) {
    ui.add(Label::new(RichText::new(key).size(13.0).color(MUTED)));
    let v = val.filter(|s| !s.is_empty()).unwrap_or("-");
    ui.add(Label::new(RichText::new(v).size(13.0).color(TEXT)));
    ui.end_row();
}

fn pending_f32(p: &Option<(f32, Instant)>) -> Option<f32> {
    p.as_ref().map(|(v, _)| *v)
}

fn fmt_db(v: f32) -> String {
    let v = if v.abs() < 0.05 { 0.0 } else { v };
    format!("{v:.1} dB")
}

/// Returns Some(new value) when the slider was moved.
fn eq_row(ui: &mut Ui, label: &str, tip: &str, value: f32, enabled: bool) -> Option<f32> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.add_sized(
            Vec2::new(46.0, 22.0),
            Label::new(RichText::new(label).size(14.0).color(TEXT)),
        );
        let val_w = 68.0;
        let slider_w = (ui.available_width() - val_w - 10.0).max(90.0);
        ui.spacing_mut().slider_width = slider_w;
        let mut v = value;
        let resp = ui
            .add_enabled(
                enabled,
                Slider::new(&mut v, -6.0..=0.0).step_by(0.5).show_value(false),
            )
            .on_hover_text(tip);
        if resp.changed() {
            out = Some(v);
        }
        ui.add_sized(
            Vec2::new(val_w, 22.0),
            Label::new(
                RichText::new(fmt_db(value))
                    .size(13.5)
                    .color(if enabled { TEXT } else { MUTED })
                    .monospace(),
            )
            .halign(Align::RIGHT),
        );
    });
    out
}

fn eq_unavailable(ui: &mut Ui, label: &str) {
    ui.horizontal(|ui| {
        ui.add_sized(
            Vec2::new(46.0, 22.0),
            Label::new(RichText::new(label).size(14.0).color(MUTED)),
        );
        ui.add(Label::new(
            RichText::new("Not exposed by this firmware")
                .size(12.5)
                .color(DIM),
        ));
    });
}

#[derive(Clone, Copy)]
enum TIcon {
    Prev,
    PlayPause,
    Next,
}

fn transport_button(ui: &mut Ui, icon: TIcon, enabled: bool) -> bool {
    let size = Vec2::new(58.0, 40.0);
    let (rect, resp) = ui.allocate_exact_size(
        size,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hovered = enabled && resp.hovered();
    let p = ui.painter_at(rect);
    let bg = if hovered { CARD_HI } else { CARD_DARK };
    let border = if hovered {
        Stroke::new(1.0, ACCENT)
    } else {
        Stroke::new(1.0, BORDER)
    };
    p.rect_filled(rect, CornerRadius::same(10), bg);
    p.rect_stroke(rect, CornerRadius::same(10), border, StrokeKind::Inside);
    let col: Color32 = if enabled { TEXT } else { DIM };
    let c = rect.center();
    match icon {
        TIcon::Prev => {
            p.add(Shape::convex_polygon(
                vec![
                    Pos2::new(c.x + 8.0, c.y - 9.0),
                    Pos2::new(c.x + 8.0, c.y + 9.0),
                    Pos2::new(c.x - 6.0, c.y),
                ],
                col,
                Stroke::NONE,
            ));
            p.rect_filled(
                Rect::from_min_max(Pos2::new(c.x - 12.0, c.y - 9.0), Pos2::new(c.x - 9.0, c.y + 9.0)),
                CornerRadius::same(1),
                col,
            );
        }
        TIcon::Next => {
            p.add(Shape::convex_polygon(
                vec![
                    Pos2::new(c.x - 8.0, c.y - 9.0),
                    Pos2::new(c.x - 8.0, c.y + 9.0),
                    Pos2::new(c.x + 6.0, c.y),
                ],
                col,
                Stroke::NONE,
            ));
            p.rect_filled(
                Rect::from_min_max(Pos2::new(c.x + 9.0, c.y - 9.0), Pos2::new(c.x + 12.0, c.y + 9.0)),
                CornerRadius::same(1),
                col,
            );
        }
        TIcon::PlayPause => {
            p.rect_filled(
                Rect::from_min_max(Pos2::new(c.x - 8.5, c.y - 9.0), Pos2::new(c.x - 3.5, c.y + 9.0)),
                CornerRadius::same(1),
                col,
            );
            p.rect_filled(
                Rect::from_min_max(Pos2::new(c.x + 3.5, c.y - 9.0), Pos2::new(c.x + 8.5, c.y + 9.0)),
                CornerRadius::same(1),
                col,
            );
        }
    }
    enabled && resp.clicked()
}

fn source_button(ui: &mut Ui, input: Input, active: bool, width: f32, online: bool) -> bool {
    let (fill, stroke, col) = if active {
        (ACCENT_SOFT, Stroke::new(1.0, ACCENT), ACCENT_TEXT)
    } else {
        (CARD_HI, Stroke::new(1.0, BORDER), TEXT)
    };
    let btn = Button::new(RichText::new(input.label()).size(13.0).color(col))
        .fill(fill)
        .stroke(stroke)
        .min_size(Vec2::new(width, 40.0));
    ui.add_enabled(online, btn).clicked()
}

fn toggle(ui: &mut Ui, on: bool, enabled: bool) -> bool {
    let size = Vec2::new(44.0, 24.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let p = ui.painter_at(rect);
    let bg = if !enabled {
        CARD_HI
    } else if on {
        ACCENT
    } else {
        Color32::from_rgb(52, 58, 68)
    };
    p.rect_filled(rect, CornerRadius::same(12), bg);
    let kx = if on {
        rect.right() - 12.0
    } else {
        rect.left() + 12.0
    };
    p.circle_filled(
        Pos2::new(kx, rect.center().y),
        9.0,
        if enabled { TEXT } else { MUTED },
    );
    enabled && resp.clicked()
}

// ------------------------------------------------------------ dial geometry
fn angle_pos(center: Pos2, r: f32, t: f32) -> Pos2 {
    let rad = (135.0 + t * 270.0).to_radians();
    center + Vec2::new(rad.cos() * r, rad.sin() * r)
}

fn arc_pts(center: Pos2, r: f32, t0: f32, t1: f32) -> Vec<Pos2> {
    let n = 48;
    (0..=n)
        .map(|i| angle_pos(center, r, t0 + (t1 - t0) * i as f32 / n as f32))
        .collect()
}

fn value_from_pointer(center: Pos2, pos: Pos2) -> u8 {
    let dx = pos.x - center.x;
    let dy = pos.y - center.y;
    let mut ang = dy.atan2(dx).to_degrees();
    if ang < 0.0 {
        ang += 360.0;
    }
    let t = if ang >= 135.0 {
        (ang - 135.0) / 270.0
    } else if ang <= 45.0 {
        (ang + 360.0 - 135.0) / 270.0
    } else if ang < 90.0 {
        0.0
    } else {
        1.0
    };
    (t.clamp(0.0, 1.0) * 100.0).round() as u8
}

// ------------------------------------------------------------ config
fn config_path() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("lsxctl").join("config.txt"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|d| d.join("lsxctl").join("config.txt"))
    }
}

fn load_config() -> (String, u16) {
    let mut host = DEFAULT_HOST.to_string();
    let mut port = DEFAULT_PORT;
    if let Some(path) = config_path() {
        if let Ok(txt) = fs::read_to_string(path) {
            for line in txt.lines() {
                if let Some(v) = line.strip_prefix("host=") {
                    if !v.trim().is_empty() {
                        host = v.trim().to_string();
                    }
                } else if let Some(v) = line.strip_prefix("port=") {
                    if let Ok(p) = v.trim().parse::<u16>() {
                        port = p;
                    }
                }
            }
        }
    }
    (host, port)
}

fn save_png(path: &str, image: &egui::ColorImage) {
    let w = image.width();
    let h = image.height();
    if let Ok(file) = fs::File::create(path) {
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        if let Ok(mut writer) = enc.write_header() {
            let mut data = Vec::with_capacity(w * h * 4);
            for p in image.pixels() {
                data.extend_from_slice(&[p.r(), p.g(), p.b(), p.a()]);
            }
            let _ = writer.write_image_data(&data);
        }
    }
}

fn save_config(host: &str, port: u16) {
    if let Some(path) = config_path() {
        if let Some(dir) = path.parent() {
            let _ = fs::create_dir_all(dir);
        }
        let _ = fs::write(&path, format!("host={host}\nport={port}\n"));
    }
}
