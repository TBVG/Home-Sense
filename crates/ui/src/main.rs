// SPDX-License-Identifier: AGPL-3.0-or-later
mod engine;
mod linkrt;
mod plan;
mod view3d;

use analysis::{
    aploc::{fit_aps, ApFit},
    personloc,
    who::{verdict as who_verdict, Features, Verdict, Who},
    security::{AwayMonitor, Inputs, OpeningState, Phase},
    map::{detect_barriers, floor_loss_db, locate, Barrier, Fix},
    monitor::Movement,
    openings::{classify, untrainable_reason, Class},
    sound::SoundMotion,
};
use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense};
use engine::{now_ms, AudioStatus, Engine};
use plan::{draw_floor, draw_grid, st, Blob, Figure, PlanData, GRID_H, GRID_W};
use storage::{new_id, now_unix, AlertLabel, AlertRecord, AppState, ApStat, Floor, House, MotionSample, MoverSample, ObjectKind, OpenState, Opening, OpeningKind, PlacedObject, WhoLabel, RoomScan, Sensitivity, Spot, Store, TrainingSegment, UserWall};

#[derive(PartialEq, Clone, Copy)]
enum Tool {
    None,
    Spot,
    Door,
    Window,
    SoundScan,
    Object(ObjectKind),
    Wall,
    MoveObject,
    Computer,
}

/// One stretch of continuous movement being measured, so it can be saved as a single example.
struct Episode {
    start: std::time::Instant,
    last: std::time::Instant,
    sizes: Vec<f32>,
    speeds: Vec<f32>,
    ratios: Vec<f32>,
}

enum CaptureKind {
    Spot { label: String, with_sound: bool },
    Train { opening_id: String, state: OpenState },
}

struct Capture {
    kind: CaptureKind,
    x: f32,
    y: f32,
    start_ms: u64,
    started: std::time::Instant,
}

#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    DeleteHouse,
    DeleteAll,
    Remap,
}

enum Screen {
    KeychainError(String),
    Consent,
    Main,
}

#[derive(Default)]
struct Derived {
    key: (u64, usize, usize, usize),
    fix: Option<Fix>,
    classes: Vec<Class>,
    barriers: Option<Result<Vec<Barrier>, String>>,
    link_weights: std::collections::HashMap<String, f32>,
    ap_fits: Vec<ApFit>,
}

/// Pet-safe listening schedule: sound on for LISTEN_ON_SECS out of every LISTEN_CYCLE_SECS.
const LISTEN_ON_SECS: u64 = 90;
const LISTEN_CYCLE_SECS: u64 = 240;

fn in_quiet_hours(h: &House) -> bool {
    use chrono::Timelike;
    if !h.quiet_hours || h.quiet_start_hour == h.quiet_end_hour {
        return false;
    }
    let now = chrono::Local::now().hour() as u8;
    let (s, e) = (h.quiet_start_hour, h.quiet_end_hour);
    if s < e { now >= s && now < e } else { now >= s || now < e }
}

struct App {
    store: Option<Store>,
    screen: Screen,
    state: AppState,
    consent_check: bool,
    engine: Engine,
    houses: Vec<(String, String)>,
    house: Option<House>,
    floor_idx: usize,
    paused: bool,
    tool: Tool,
    capture: Option<Capture>,
    room_scan_target: Option<(f32, f32)>,
    status: String,
    show_settings: bool,
    show_signals: bool,
    show_houses: bool,
    stacked: bool,
    show_layout: bool,
    show_barriers: bool,
    show_aps: bool,
    show_coverage: bool,
    sync_undo: Option<Vec<Floor>>,
    sync_note: String,
    sync_key: Option<(u64, String, usize)>,
    linkrt: linkrt::LinkRuntime,
    /// Wi-Fi evidence combined across linked devices, when at least two devices are sharing it.
    team_wifi: Option<analysis::wifiteam::TeamWifi>,
    /// Follows the movement over time on each floor, so the drawn spot is steadier than any single guess.
    tracks: std::cell::RefCell<std::collections::HashMap<usize, analysis::track::Tracker>>,
    spot_tip: Option<String>,
    link_code_input: String,
    /// Waiting for the second click that replaces the pairing code.
    rekey_confirm: bool,
    link_peers_text: String,
    pending_teach: Option<WhoLabel>,
    episode: Option<Episode>,
    selected_object: Option<String>,
    wall_start: Option<(f32, f32)>,
    away: AwayMonitor,
    banner: Option<String>,
    health_msg: Option<String>,
    health_notified: bool,
    events_seen: usize,
    last_tick: std::time::SystemTime,
    last_heartbeat: std::time::Instant,
    restore_gap: Option<(u64, u64)>,
    away_classes: Vec<(String, String, analysis::openings::Class)>,
    away_classes_scan: u64,
    alerts_open: bool,
    view3d: bool,
    cam: view3d::Camera,
    wizard: bool,
    wizard_floor: String,
    wizard_sound: bool,
    wizard_level: i32,
    muted: bool,
    duty_epoch: std::time::Instant,
    sound_off_reason: String,
    force_audio_until: Option<std::time::Instant>,
    pending_scan: Option<(f32, f32)>,
    guided_since: Option<std::time::Instant>,
    new_floor_name: String,
    new_floor_level: i32,
    new_house_name: String,
    rename_buf: String,
    spot_label: String,
    selected_opening: Option<String>,
    confirm: Option<Confirm>,
    backup_pass: String,
    derived: Derived,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::light());
        let mut app = Self {
            store: None, screen: Screen::Consent, state: AppState::default(), consent_check: false,
            engine: Engine::new(&cc.egui_ctx), houses: vec![], house: None, floor_idx: 0, paused: false,
            tool: Tool::None, capture: None, room_scan_target: None, status: String::new(),
            show_settings: false, show_signals: false, show_houses: false, stacked: false, show_layout: true, show_barriers: true, show_aps: true, show_coverage: false, sync_undo: None, sync_note: String::new(), sync_key: None, linkrt: Default::default(), team_wifi: None, tracks: Default::default(), spot_tip: None, link_code_input: String::new(), rekey_confirm: false, link_peers_text: String::new(), pending_teach: None, episode: None, selected_object: None, wall_start: None, away: AwayMonitor::new(), banner: None, health_msg: None, health_notified: false, events_seen: 0, last_tick: std::time::SystemTime::now(), last_heartbeat: std::time::Instant::now(), restore_gap: None, away_classes: vec![], away_classes_scan: u64::MAX, alerts_open: false, view3d: true, cam: view3d::Camera::default(),
            wizard: false, wizard_floor: String::new(), wizard_sound: false, wizard_level: 0, muted: false, duty_epoch: std::time::Instant::now(), sound_off_reason: String::new(), force_audio_until: None, pending_scan: None, guided_since: None,
            new_floor_name: String::new(), new_floor_level: 0, new_house_name: String::new(), rename_buf: String::new(),
            spot_label: String::new(), selected_opening: None, confirm: None,
            backup_pass: String::new(), derived: Derived::default(),
        };
        app.open_store();
        app
    }

    fn open_store(&mut self) {
        match Store::open_default() {
            Ok(s) => {
                self.state = s.load_state();
                self.houses = s.list_houses();
                let want = self.state.active_house.clone();
                let id = want.filter(|w| self.houses.iter().any(|h| &h.0 == w)).or_else(|| self.houses.first().map(|h| h.0.clone()));
                if let Some(id) = id {
                    self.house = s.load_house(&id).ok();
                }
                if self.house.as_ref().map_or(false, |h| h.away_armed) {
                    self.away.arm(now_ms(), 0);
                    let hb = self.state.heartbeat_unix;
                    if hb > 0 && now_unix() > hb + 120 {
                        self.restore_gap = Some((hb, now_unix()));
                    }
                }
                self.screen = if self.state.consent_given { Screen::Main } else { Screen::Consent };
                self.store = Some(s);
            }
            Err(e) => self.screen = Screen::KeychainError(e.to_string()),
        }
    }

    fn save(&mut self) {
        if let (Some(s), Some(h)) = (&self.store, &self.house) {
            if let Err(e) = s.save_house(h) {
                self.status = format!("Could not save: {e}");
            }
        }
    }

    fn switch_house(&mut self, id: &str) {
        if let Some(s) = &self.store {
            self.house = s.load_house(id).ok();
            self.state.active_house = Some(id.to_string());
            let _ = s.save_state(&self.state);
        }
        if self.away.armed_at().is_some() {
            self.away.disarm();
            self.status = "Away mode was disarmed because you switched houses.".into();
        }
        self.selected_object = None;
        self.wall_start = None;
        self.banner = None;
        self.health_msg = None;
        self.floor_idx = 0;
        self.view3d = true;
        self.capture = None;
        self.selected_opening = None;
        self.tool = Tool::None;
        self.engine.clear_live();
        self.engine.stop_audio(); // sound restarts with a fresh self-test for the new house
        self.derived = Derived::default();
    }

    fn refresh_houses(&mut self) {
        if let Some(s) = &self.store {
            self.houses = s.list_houses();
        }
    }

    fn mapped(&self) -> bool {
        self.house.as_ref().map_or(false, |h| !h.floors.is_empty())
    }

    /// Start/stop real sensors according to pause, settings and whether a house is being mapped.
    fn sync_sensing(&mut self) {
        let active = matches!(self.screen, Screen::Main) && self.mapped() && !self.paused;
        let (wifi, sound, pet, quiet) = self.house.as_ref().map_or((false, false, true, false), |h| (h.wifi_enabled, h.sound_enabled, h.pet_safe, in_quiet_hours(h)));
        self.engine.set_wifi_active(active && wifi);
        let forced = self.force_audio_until.map_or(false, |t| std::time::Instant::now() < t) || self.engine.room_scan_active();
        let on_window = !pet || forced || self.duty_epoch.elapsed().as_secs() % LISTEN_CYCLE_SECS < LISTEN_ON_SECS;
        let disabled = matches!(self.engine.audio_status, AudioStatus::Disabled(_));
        let (want, reason) = if !active {
            (false, "paused")
        } else if !sound {
            (false, "turned off in Settings")
        } else if self.muted {
            (false, "muted")
        } else if quiet {
            (false, "quiet hours")
        } else if disabled {
            (false, "disabled, see below")
        } else if !on_window {
            (false, "pet-safe rest period")
        } else {
            (true, "")
        };
        self.sound_off_reason = reason.into();
        let amp = if pet { audio::PET_SAFE_AMPLITUDE } else { audio::NORMAL_AMPLITUDE };
        if self.engine.audio_running() && (self.engine.amplitude_in_use() - amp).abs() > 1e-3 {
            self.engine.stop_audio();
        }
        if want && !self.engine.audio_running() {
            self.engine.start_audio(amp);
        } else if !want && self.engine.audio_running() {
            self.engine.stop_audio();
        }
    }

    /// Ask for a sound scan at (x, y). It starts once the speaker/microphone are running and tested.
    fn request_room_scan(&mut self, x: f32, y: f32) {
        let Some(h) = &self.house else { return };
        if in_quiet_hours(h) {
            self.status = "Sound is not played during quiet hours.".into();
        } else if self.muted {
            self.status = "Sound is muted (button at the top).".into();
        } else if !h.sound_enabled {
            self.status = "Sound sensing is off in Settings.".into();
        } else if let AudioStatus::Disabled(r) = &self.engine.audio_status {
            self.status = format!("Sound scan not done: {r}");
        } else {
            self.pending_scan = Some((x, y));
            self.force_audio_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
            self.status = "Sound scan will start when the speaker is ready. Please stay quiet.".into();
        }
    }

    fn set_paused(&mut self, p: bool) {
        self.paused = p;
        self.sync_sensing();
        if p {
            self.capture = None;
            self.status = "Paused. All sensing is stopped.".into();
        } else {
            self.status.clear();
        }
    }

    fn refresh_derived(&mut self) {
        let Some(h) = &self.house else { return };
        let Some(fl) = h.floors.get(self.floor_idx) else { return };
        let spots: usize = h.floors.iter().map(|f| f.spots.len()).sum();
        let train: usize = fl.openings.iter().map(|o| o.training.len() + 1).sum();
        let key = (self.engine.live.scans, spots, train, self.floor_idx);
        if key == self.derived.key && self.derived.barriers.is_some() {
            return;
        }
        let now = now_ms();
        let stats = self.engine.live.stats_between(now.saturating_sub(120_000), now);
        self.derived = Derived {
            key,
            fix: if h.wifi_enabled { locate(&stats, &h.floors) } else { None },
            classes: fl.openings.iter().map(|o| classify(o, &stats)).collect(),
            barriers: Some(detect_barriers(fl)),
            link_weights: analysis::monitor::link_weights(&self.engine.live, now),
            ap_fits: fit_aps(&fl.spots),
        };
    }

    fn service_capture(&mut self) {
        // Wi-Fi spot / training capture
        if let Some(c) = &self.capture {
            let now = now_ms();
            let stats: Vec<ApStat> = self.engine.live.stats_between(c.start_ms, now);
            let multi = stats.iter().filter(|a| a.n >= 2).count();
            let done = multi >= 3;
            let timeout = c.started.elapsed().as_secs() >= 90 || (self.engine.wifi_error.is_some() && stats.is_empty() && c.started.elapsed().as_secs() >= 8);
            if done || timeout {
                let c = self.capture.take().unwrap();
                let needed = if matches!(c.kind, CaptureKind::Train { .. }) { 2 } else { 3 };
                if stats.len() < needed {
                    self.status = format!("Not saved: only {} access point(s) measured (need {needed}+). {}", stats.len(), self.engine.wifi_error.clone().map_or("Try again, or check that Wi-Fi sensing is on.".to_string(), |e| format!("Wi-Fi problem: {e}")));
                    return;
                }
                let fi = self.floor_idx;
                let mut want_scan: Option<(f32, f32)> = None;
                let Some(h) = &mut self.house else { return };
                match c.kind {
                    CaptureKind::Spot { label, with_sound } => {
                        h.floors[fi].spots.push(Spot { source: None, id: new_id(), x: c.x, y: c.y, label: if label.trim().is_empty() { None } else { Some(label.trim().into()) }, taken_unix: now_unix(), aps: stats.clone() });
                        self.status = format!("Spot saved from {} access points.", stats.len());
                        if with_sound {
                            want_scan = Some((c.x, c.y));
                        }
                    }
                    CaptureKind::Train { opening_id, state } => {
                        if let Some(o) = h.floors[fi].openings.iter_mut().find(|o| o.id == opening_id) {
                            o.training.push(TrainingSegment { state, taken_unix: now_unix(), aps: stats });
                            self.status = "Recording saved.".into();
                        }
                    }
                }
                self.save();
                self.derived = Derived::default();
                if let Some((x, y)) = want_scan {
                    let keep = std::mem::take(&mut self.status);
                    self.request_room_scan(x, y);
                    self.status = format!("{keep} {}", self.status);
                }
            }
        }
        // start a requested sound scan once sound is ready
        if let Some((x, y)) = self.pending_scan {
            match self.engine.audio_status.clone() {
                AudioStatus::Ready(_) if self.engine.audio_running() && !self.engine.room_scan_active() => {
                    self.engine.begin_room_scan();
                    self.room_scan_target = Some((x, y));
                    self.pending_scan = None;
                    self.status = "Sound scan running, please stay quiet.".into();
                }
                AudioStatus::Disabled(r) => {
                    self.pending_scan = None;
                    self.status = format!("Sound scan not done: {r}");
                }
                _ => {
                    if self.force_audio_until.map_or(true, |t| std::time::Instant::now() >= t) {
                        self.pending_scan = None;
                        self.status = "Sound scan did not start: the speaker/microphone were not ready in time.".into();
                    }
                }
            }
        }
        // sound scan result
        if let Some(r) = self.engine.take_room_scan() {
            if let Some((x, y)) = self.room_scan_target.take() {
                match r {
                    Ok(echoes) => {
                        let n = echoes.len();
                        if let Some(h) = &mut self.house {
                            h.floors[self.floor_idx].room_scans.push(RoomScan { id: new_id(), x, y, taken_unix: now_unix(), echoes });
                        }
                        self.status = format!("Sound scan saved: {n} echo(es) found above the noise.");
                        self.save();
                    }
                    Err(e) => self.status = format!("Sound scan not saved: {e}"),
                }
            }
        }
    }

    fn click_plan(&mut self, x: f32, y: f32) {
        let fi = self.floor_idx;
        match self.tool {
            Tool::Spot => {
                if self.capture.is_some() {
                    return;
                }
                if !self.house.as_ref().map_or(false, |h| h.wifi_enabled) || self.paused {
                    self.status = "Wi-Fi sensing is off or paused.".into();
                    return;
                }
                let with_sound = self.wizard_sound && self.house.as_ref().map_or(false, |h| h.floors[fi].spots.is_empty());
                self.capture = Some(Capture { kind: CaptureKind::Spot { label: self.spot_label.clone(), with_sound }, x, y, start_ms: now_ms(), started: std::time::Instant::now() });
                self.spot_label.clear();
            }
            Tool::Door | Tool::Window => {
                let kind = if self.tool == Tool::Door { OpeningKind::Door } else { OpeningKind::Window };
                let id = new_id();
                if let Some(h) = &mut self.house {
                    h.floors[fi].openings.push(Opening { id: id.clone(), kind, x, y, horizontal: true, label: None, training: vec![] });
                }
                self.selected_opening = Some(id);
                self.tool = Tool::None;
                self.status = "Placed, shown as unknown until trained. Use the panel on the right to train it.".into();
                self.save();
            }
            Tool::SoundScan => {
                self.request_room_scan(x, y);
                self.tool = Tool::None;
            }
            Tool::Object(kind) => {
                let (w, d, hh) = kind.default_size();
                let id = new_id();
                if let Some(h) = &mut self.house {
                    h.floors[fi].objects.push(PlacedObject { id: id.clone(), kind, x, y, w, d, h: hh, rot_deg: 0.0, label: None });
                }
                self.selected_object = Some(id);
                self.selected_opening = None;
                self.tool = Tool::None;
                self.status = format!("{} placed. Use the panel on the right to rotate, resize or move it.", kind.name());
                self.save();
            }
            Tool::Wall => {
                match self.wall_start {
                    None => self.wall_start = Some((x, y)),
                    Some(a) => {
                        if a != (x, y) {
                            if let Some(h) = &mut self.house {
                                h.floors[fi].walls.push(UserWall { id: new_id(), a, b: (x, y) });
                            }
                            self.save();
                        }
                        self.wall_start = Some((x, y));
                    }
                }
            }
            Tool::Computer => {
                if let Some(h) = &mut self.house {
                    h.floors[fi].computer = Some((x, y));
                }
                self.tool = Tool::None;
                self.status = "This computer is now marked on the map. Movement is located relative to it.".into();
                self.save();
            }
            Tool::MoveObject => {
                if let (Some(id), Some(h)) = (self.selected_object.clone(), &mut self.house) {
                    if let Some(o) = h.floors[fi].objects.iter_mut().find(|o| o.id == id) {
                        o.x = x;
                        o.y = y;
                    }
                }
                self.tool = Tool::None;
                self.save();
            }
            Tool::None => {
                let hit_opening = self.house.as_ref().and_then(|h| {
                    h.floors[fi].openings.iter().find(|o| (o.x - x).abs() < 0.8 && (o.y - y).abs() < 0.8).map(|o| o.id.clone())
                });
                if hit_opening.is_some() {
                    self.selected_opening = hit_opening;
                    self.selected_object = None;
                } else {
                    let hit_obj = self.house.as_ref().and_then(|h| h.floors[fi].objects.iter().rev().find(|o| o.contains(x, y, 0.1)).map(|o| o.id.clone()));
                    self.selected_opening = None;
                    self.selected_object = hit_obj;
                }
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.engine.poll();
        if let Some((snr, rate)) = self.engine.new_selftest.take() {
            if let Some(h) = &mut self.house {
                h.cache.audio_self_test_unix = Some(now_unix());
                h.cache.audio_self_test_snr_db = Some(snr);
                h.cache.audio_sample_rate = Some(rate);
            }
            self.save();
        }
        self.sync_sensing();
        self.service_capture();
        self.refresh_derived();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.wall_start = None;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));

        match &self.screen {
            Screen::KeychainError(e) => {
                let e = e.clone();
                egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::WHITE)).show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(120.0);
                        ui.heading("Secure storage unavailable");
                        ui.label(format!("{e}\n\nThis app stores data encrypted with a key in your operating system's keychain.\nIt will not store anything without it (there is no unencrypted fallback)."));
                        if ui.button("Try again").clicked() {
                            self.open_store();
                        }
                    });
                });
                return;
            }
            Screen::Consent => {
                egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::WHITE)).show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(60.0);
                        ui.heading("Before you start");
                        ui.add_space(10.0);
                        ui.set_max_width(560.0);
                        ui.label("This app senses movement and breathing in your home using this computer's Wi-Fi radio and, optionally, its speaker and microphone.\n\n\
                                  Everyone who lives in or regularly visits the home should know about this and agree.\n\n\
                                  Everything stays on this computer, encrypted. By default the app makes no network connections. It has no accounts and sends no telemetry. Only if you turn on \"Link my other devices\" does it talk to your own paired devices on your home network, and never to the internet.\n\n\
                                  Sound sensing uses ultrasound (about 18-20 kHz). It is inaudible to most adults but may bother pets such as dogs, cats and small rodents.\n\n\
                                  The Pause button stops all sensing immediately.");
                        ui.add_space(12.0);
                        ui.checkbox(&mut self.consent_check, "Everyone in my home knows about this and agrees.");
                        ui.add_space(8.0);
                        if ui.add_enabled(self.consent_check, egui::Button::new("Continue")).clicked() {
                            self.state.consent_given = true;
                            if let Some(s) = &self.store {
                                let _ = s.save_state(&self.state);
                            }
                            self.screen = Screen::Main;
                        }
                    });
                });
                return;
            }
            Screen::Main => {}
        }

        if let Some(h) = &self.house {
            let (z, r) = match h.away.sensitivity {
                Sensitivity::Low => (3.0, 1.2),
                Sensitivity::Medium => (2.5, 1.15),
                Sensitivity::High => (2.0, 1.1),
            };
            self.engine.fast_z = z;
            self.engine.fast_rel = r;
        }
        self.link_tick(ctx);
        self.tick_security(ctx);
        self.track_episode();
        if let Some(w) = self.pending_teach.take() {
            if let Some(f) = self.movement_features() {
                if let Some(h) = &mut self.house {
                    h.motion_samples.push(MotionSample { at_unix: now_unix(), who: w, size_db: f.size_db, speed_mps: f.speed_mps, wifi_ratio: f.wifi_ratio });
                    while h.motion_samples.len() > 300 {
                        h.motion_samples.remove(0);
                    }
                }
                self.save();
                self.status = format!("Thanks, saved as {w:?}. The more you teach it, the better it tells them apart.");
            } else {
                self.status = "That movement stopped before it could be measured.".into();
            }
        }
        self.top_bar(ctx);
        self.banner_panel(ctx);
        if self.mapped() {
            self.floor_panel(ctx);
            self.side_panel(ctx);
            self.object_panel(ctx);
            self.status_panel(ctx);
        }
        self.central(ctx);
        self.windows(ctx);
    }
}

impl App {
    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top").frame(egui::Frame::new().fill(Color32::WHITE).inner_margin(8.0)).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if self.mapped() {
                    for (t, lbl, tip) in [(Tool::Spot, "I'm here", "Map a spot: stand somewhere and click that place"), (Tool::Door, "Door", "Place a door"), (Tool::Window, "Window", "Place a window"), (Tool::SoundScan, "Sound scan", "Scan the room you are in with sound")] {
                        if ui.selectable_label(self.tool == t, lbl).on_hover_text(tip).clicked() {
                            self.tool = if self.tool == t { Tool::None } else { t };
                        }
                    }
                    match self.away.phase(now_ms()) {
                        Phase::Disarmed => {
                            if ui.button(RichText::new("Arm: I'm leaving").color(Color32::from_rgb(30, 120, 70)).strong()).clicked() {
                                self.arm();
                            }
                        }
                        Phase::Arming(left) => {
                            if ui.button(format!("Arming... {} s (cancel)", left / 1000 + 1)).clicked() {
                                self.disarm();
                            }
                        }
                        Phase::Armed => {
                            if ui.button(RichText::new("ARMED: I'm home").color(Color32::from_rgb(190, 40, 40)).strong()).clicked() {
                                self.disarm();
                            }
                        }
                    }
                    if self.tool == Tool::Spot {
                        ui.add(egui::TextEdit::singleline(&mut self.spot_label).hint_text("name this spot (optional)").desired_width(150.0));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(RichText::new("\u{2699}").size(18.0)).on_hover_text("Settings").clicked() {
                        self.show_settings = true;
                    }
                    let cur = self.house.as_ref().map_or("no house".to_string(), |h| h.name.clone());
                    let mut pick: Option<String> = None;
                    egui::ComboBox::from_id_salt("houses").selected_text(cur).show_ui(ui, |ui| {
                        for (id, name) in &self.houses {
                            if ui.selectable_label(self.house.as_ref().map_or(false, |h| &h.id == id), name).clicked() {
                                pick = Some(id.clone());
                            }
                        }
                        ui.separator();
                        if ui.button("Manage houses...").clicked() {
                            self.show_houses = true;
                        }
                    });
                    if let Some(id) = pick {
                        self.switch_house(&id);
                    }
                    if self.mapped() {
                        let label = if self.paused { RichText::new("Resume sensing").color(Color32::from_rgb(30, 120, 70)) } else { RichText::new("Pause sensing").color(Color32::from_rgb(170, 50, 40)) };
                        if ui.button(label).clicked() {
                            self.set_paused(!self.paused);
                        }
                        ui.toggle_value(&mut self.show_signals, "Signals");
                        let unseen = self.house.as_ref().map_or(0, |h| h.alerts.iter().filter(|a| !a.seen).count());
                        if ui.button(if unseen > 0 { format!("Alerts ({unseen})") } else { "Alerts".to_string() }).clicked() {
                            self.alerts_open = true;
                        }
                        if self.house.as_ref().map_or(false, |h| h.sound_enabled) {
                            let l = if self.muted { "Sound: muted" } else { "Sound: on" };
                            if ui.selectable_label(self.muted, l).on_hover_text("Mute sound without pausing Wi-Fi sensing (for example when a pet is near)").clicked() {
                                self.muted = !self.muted;
                            }
                        }
                    }
                });
            });
        });
    }

    fn floor_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("floors").exact_width(150.0).frame(egui::Frame::new().fill(Color32::WHITE).inner_margin(8.0)).show(ctx, |ui| {
            ui.label(RichText::new("Floors").strong());
            let mut order: Vec<usize> = (0..self.house.as_ref().unwrap().floors.len()).collect();
            order.sort_by_key(|i| std::cmp::Reverse(self.house.as_ref().unwrap().floors[*i].level));
            for i in order {
                let name = self.house.as_ref().unwrap().floors[i].name.clone();
                if ui.selectable_label(self.floor_idx == i, name).clicked() {
                    self.floor_idx = i;
                    self.selected_opening = None;
                }
            }
            ui.separator();
            ui.add(egui::TextEdit::singleline(&mut self.new_floor_name).hint_text("new floor name").desired_width(110.0));
            ui.horizontal(|ui| {
                ui.label("level");
                ui.add(egui::DragValue::new(&mut self.new_floor_level));
            });
            if ui.add_enabled(!self.new_floor_name.trim().is_empty(), egui::Button::new("Add floor")).clicked() {
                let f = Floor { id: new_id(), name: self.new_floor_name.trim().into(), level: self.new_floor_level, spots: vec![], openings: vec![], room_scans: vec![], objects: vec![], walls: vec![], computer: None };
                let h = self.house.as_mut().unwrap();
                h.floors.push(f);
                self.floor_idx = h.floors.len() - 1;
                self.new_floor_name.clear();
                self.save();
            }
            ui.separator();
            ui.label(RichText::new("View").strong());
            ui.horizontal(|ui| {
                if ui.selectable_label(self.view3d, "3D").clicked() {
                    self.view3d = true;
                }
                if ui.selectable_label(!self.view3d, "Top").on_hover_text("Flat top-down plan, best for mapping").clicked() {
                    self.view3d = false;
                    self.stacked = false;
                }
            });
            if ui.checkbox(&mut self.stacked, "Stacked floors").changed() && self.stacked {
                self.view3d = true;
            }
            if self.view3d {
                ui.checkbox(&mut self.cam.cutaway, "Cut away front walls");
            }
            if self.view3d && ui.button("Reset view").clicked() {
                self.cam = view3d::Camera::default();
            }
            ui.separator();
            ui.label(RichText::new("Layout (placed by you)").strong());
            egui::ComboBox::from_id_salt("add_obj").selected_text("Add furniture...").width(112.0).show_ui(ui, |ui| {
                for k in ObjectKind::ALL {
                    if ui.selectable_label(false, k.name()).clicked() {
                        self.tool = Tool::Object(k);
                        self.wall_start = None;
                    }
                }
            });
            if ui.selectable_label(self.tool == Tool::Computer, "Mark this computer").on_hover_text("Click where this computer sits. Movement is located relative to it.").clicked() {
                self.tool = if self.tool == Tool::Computer { Tool::None } else { Tool::Computer };
                self.wall_start = None;
            }
            if ui.selectable_label(self.tool == Tool::Wall, "Draw wall").clicked() {
                self.tool = if self.tool == Tool::Wall { Tool::None } else { Tool::Wall };
                self.wall_start = None;
            }
            if self.tool == Tool::Wall {
                ui.label(RichText::new("Click corners one after another. Esc or Finish line ends the line.").small().color(Color32::from_gray(110)));
                if ui.button("Finish line").clicked() {
                    self.wall_start = None;
                }
                if ui.button("Undo last wall").clicked() {
                    let fi = self.floor_idx;
                    if let Some(h) = &mut self.house {
                        h.floors[fi].walls.pop();
                    }
                    self.save();
                }
            }
            ui.checkbox(&mut self.show_layout, "Show furniture and walls");
            ui.checkbox(&mut self.show_barriers, "Show measured barriers");
            ui.checkbox(&mut self.show_aps, "Show access points (estimated)");
            ui.checkbox(&mut self.show_coverage, "Show watched area (a guess)").on_hover_text("Green: parts of the floor this computer can watch. Uncoloured: blind spots. Based on where the routers are and how far sound reaches.");
            if ui.button("Where should this computer go?").clicked() {
                self.spot_tip = Some(self.best_spot_tip());
            }
            if let Some(t) = &self.spot_tip {
                ui.label(RichText::new(t.as_str()).small());
            }
        });
    }

    fn side_panel(&mut self, ctx: &egui::Context) {
        let Some(id) = self.selected_opening.clone() else { return };
        let fi = self.floor_idx;
        let Some(o) = self.house.as_ref().and_then(|h| h.floors[fi].openings.iter().find(|o| o.id == id).cloned()) else { return };
        egui::SidePanel::right("opening").exact_width(240.0).frame(egui::Frame::new().fill(Color32::WHITE).inner_margin(8.0)).show(ctx, |ui| {
            ui.label(RichText::new(if o.kind == OpeningKind::Door { "Door" } else { "Window" }).strong());
            let mut label = o.label.clone().unwrap_or_default();
            let mut horizontal = o.horizontal;
            let mut changed = false;
            changed |= ui.add(egui::TextEdit::singleline(&mut label).hint_text("name (optional)")).changed();
            changed |= ui.checkbox(&mut horizontal, "horizontal wall").changed();
            ui.separator();
            let n = |st| o.training.iter().filter(|t| t.state == st).count();
            ui.label(format!("recordings: {} closed, {} open", n(OpenState::Closed), n(OpenState::Open)));
            match untrainable_reason(&o) {
                Some(r) => ui.label(RichText::new(format!("Shown as unknown: {r}.")).color(Color32::from_gray(110))),
                None => ui.label("Trained."),
            };
            ui.label("Keep this computer where it normally sits. Hold the door/window in the state, press the button, and wait. Repeat a few times, alternating.");
            let busy = self.capture.is_some();
            ui.horizontal(|ui| {
                if ui.add_enabled(!busy && !self.paused, egui::Button::new("Record CLOSED")).clicked() {
                    self.capture = Some(Capture { kind: CaptureKind::Train { opening_id: id.clone(), state: OpenState::Closed }, x: o.x, y: o.y, start_ms: now_ms(), started: std::time::Instant::now() });
                }
                if ui.add_enabled(!busy && !self.paused, egui::Button::new("Record OPEN")).clicked() {
                    self.capture = Some(Capture { kind: CaptureKind::Train { opening_id: id.clone(), state: OpenState::Open }, x: o.x, y: o.y, start_ms: now_ms(), started: std::time::Instant::now() });
                }
            });
            if ui.button("Clear training").clicked() {
                if let Some(h) = &mut self.house {
                    if let Some(op) = h.floors[fi].openings.iter_mut().find(|x| x.id == id) {
                        op.training.clear();
                    }
                }
                self.save();
            }
            if ui.button("Remove").clicked() {
                if let Some(h) = &mut self.house {
                    h.floors[fi].openings.retain(|x| x.id != id);
                }
                self.selected_opening = None;
                self.save();
            }
            if changed {
                if let Some(h) = &mut self.house {
                    if let Some(op) = h.floors[fi].openings.iter_mut().find(|x| x.id == id) {
                        op.label = if label.trim().is_empty() { None } else { Some(label) };
                        op.horizontal = horizontal;
                    }
                }
                self.save();
            }
        });
    }

    fn status_panel(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("status").frame(egui::Frame::new().fill(Color32::from_gray(250)).inner_margin(8.0)).show(ctx, |ui| {
            let g = Color32::from_gray(90);
            if let Some(c) = &self.capture {
                let now = now_ms();
                let stats = self.engine.live.stats_between(c.start_ms, now);
                let multi = stats.iter().filter(|a| a.n >= 2).count();
                ui.colored_label(Color32::from_rgb(160, 90, 20), format!("Hold still, measuring... {multi}/3 access points have 2+ fresh measurements ({}s). Wi-Fi scans are throttled by the OS, so this takes 20-40 s.", c.started.elapsed().as_secs()));
            }
            if !self.status.is_empty() {
                ui.label(RichText::new(&self.status).color(g));
            }
            if self.engine.mover.is_some() {
                let counts = |w: WhoLabel| self.house.as_ref().map_or(0, |h| h.motion_samples.iter().filter(|s| s.who == w).count());
                let (np, nq, no) = (counts(WhoLabel::Person), counts(WhoLabel::Pet), counts(WhoLabel::Other));
                let shown = self.current_who().map_or("not sure yet".to_string(), |v| match v.who {
                    Who::Person(_) => format!("person ({})", v.basis),
                    Who::Pet(_) => format!("pet ({})", v.basis),
                    Who::Other(_) => format!("something else ({})", v.basis),
                    Who::Unknown(_) => "not sure yet".to_string(),
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Movement detected. Shown as: {shown}. Wrong? Correct it:")).color(Color32::from_rgb(170, 110, 20)));
                    for (lab, w) in [("It's a person", WhoLabel::Person), ("It's a pet", WhoLabel::Pet), ("Other", WhoLabel::Other)] {
                        if ui.small_button(lab).clicked() {
                            self.pending_teach = Some(w);
                        }
                    }
                    ui.label(RichText::new(format!("your corrections so far: {np} person, {nq} pet, {no} other")).small().color(g));
                });
            }
            if let Some(t) = self.guided_since {
                ui.label(RichText::new(format!("Guided walk-around ({} min so far, about 5 min total): stand in a spot, click it on the grid, hold still until saved, then move a step or two (about 1 m) and repeat. Use all areas of the floor. Spots 0.5-4 m apart are compared to find barriers.", t.elapsed().as_secs() / 60)).color(g));
                if ui.button("Finish mapping").clicked() {
                    self.guided_since = None;
                    self.tool = Tool::None;
                    self.view3d = true;
                }
            }
            if let Some(e) = &self.engine.wifi_error {
                ui.colored_label(Color32::from_rgb(160, 60, 40), format!("Wi-Fi: {e}"));
            }
            let src = if self.engine.fast_active() { ", fast link" } else { ", scans" };
            let mv = match &self.effective_movement() {
                Movement::Unknown(r) => format!("house movement (Wi-Fi{src}): -- ({r})"),
                Movement::NoUnusualVariation(c) => format!("house movement (Wi-Fi{src}): none unusual ({:.0}%)", c * 100.0),
                Movement::Moving(c) => format!("house movement (Wi-Fi{src}): movement somewhere in the house, location unknown ({:.0}%)", c * 100.0),
            };
            ui.label(RichText::new(mv).color(g));
            if let Some(pct) = self.coverage_percent() {
                ui.label(RichText::new(format!("watched by this computer: about {pct:.0}% of the mapped floor (a guess). The rest is a blind spot.")).color(g));
            }
            if self.linkrt.running() {
                let online = self.linkrt.peers.values().filter(|p| p.last.elapsed().as_secs() < 15).count();
                ui.label(RichText::new(format!("linked devices online: {online}")).color(g));
                if let Some(t) = &self.team_wifi {
                    let text = if t.router_side {
                        "Wi-Fi teamwork: one router changed on every device, so it is not counted as movement".to_string()
                    } else {
                        format!("Wi-Fi teamwork: {} of {} links disturbed{}", t.flagged, t.usable, if t.ignored_routers > 0 { format!(" ({} noisy router(s) ignored)", t.ignored_routers) } else { String::new() })
                    };
                    ui.label(RichText::new(text).color(g));
                }
                if let Some(r) = &self.linkrt.receiving {
                    ui.label(RichText::new(r.as_str()).color(Color32::from_rgb(160, 90, 20)));
                }
                let (team, other) = self.computer_floor().map(|i| self.team_peers(i)).unwrap_or_default();
                if !team.is_empty() {
                    ui.label(RichText::new(format!("working as a team on this floor: {} (they share this house plan)", team.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", "))).color(g));
                }
                if !other.is_empty() {
                    ui.label(RichText::new(format!("linked, but a different house plan, so no teamwork: {}. Copy the plan with Export and Import backup, then mark each computer.", other.join(", "))).color(Color32::from_rgb(160, 90, 20)));
                }
                for (n, place) in self.linkrt.moving_elsewhere() {
                    ui.label(RichText::new(format!("movement reported by {n}: {place}")).color(Color32::from_rgb(160, 90, 20)));
                }
            }
            if let Some(e) = self.engine.events.last() {
                ui.label(RichText::new(format!("last lasting signal change: {} access points shifted, median {:+.1} dB", e.aps, e.median_shift_db)).color(g));
            }
            if let Some(mf) = self.house.as_ref().and_then(|h| h.floors.iter().find(|f| f.computer.is_some()).map(|f| f.name.clone())) {
                ui.label(RichText::new(format!("this computer: marked by you on {mf}")).color(g));
            } else if let Some(fix) = &self.derived.fix {
                let fname = self.house.as_ref().and_then(|h| h.floors.get(fix.floor_index)).map_or("?".into(), |f| f.name.clone());
                let fc = fix.floor_confidence.map_or("only floor with matches".to_string(), |c| format!("{:.0}%", c * 100.0));
                ui.label(RichText::new(format!("this computer is probably on: {fname} (floor confidence {fc})")).color(g));
            } else {
                ui.label(RichText::new("this computer's location: -- (needs 3+ mapped spots and current Wi-Fi matches)").color(g));
            }
            if let Some(h) = &self.house {
                if h.floors.len() >= 2 {
                    let mut idx: Vec<usize> = (0..h.floors.len()).collect();
                    idx.sort_by_key(|i| h.floors[*i].level);
                    for w in idx.windows(2) {
                        let (a, b) = (&h.floors[w[0]], &h.floors[w[1]]);
                        let t = floor_loss_db(a, b).map_or("--".to_string(), |(d, n)| format!("{:+.1} dB median ({n} shared APs)", d));
                        ui.label(RichText::new(format!("signal {} minus {}: {t}", a.name, b.name)).color(g));
                    }
                }
            }
            match &self.derived.barriers {
                Some(Err(r)) => ui.label(RichText::new(format!("signal barriers: -- ({r})")).color(g)),
                Some(Ok(b)) => ui.label(RichText::new(format!("signal barriers on this floor: {}", b.len())).color(g)),
                None => ui.label(""),
            };
            let snd = match &self.engine.audio_status {
                AudioStatus::Off => format!("sound: off ({})", self.sound_off_reason),
                AudioStatus::Disabled(r) => format!("sound: disabled. {r}"),
                AudioStatus::Testing(n) => format!("sound: self-test {n}/40"),
                AudioStatus::Ready(s) => format!("sound: ready (self-test {s:.0} dB)"),
            };
            ui.label(RichText::new(snd).color(g));
            if self.house.as_ref().map_or(false, |h| h.sound_enabled && h.pet_safe) {
                ui.label(RichText::new(format!("pet-safe mode: quiet chirps, sound on {LISTEN_ON_SECS} s of every {LISTEN_CYCLE_SECS} s")).color(g));
            }
            if matches!(self.engine.audio_status, AudioStatus::Ready(_)) {
                let m = match &self.engine.sound_motion {
                    SoundMotion::Unknown(r) => format!("room motion (sound): -- ({r})"),
                    SoundMotion::Still => "room motion (sound): none".into(),
                    SoundMotion::Moving(c, r) => format!("room motion (sound): detected at about {r:.1} m ({:.0}%)", c * 100.0),
                };
                ui.label(RichText::new(m).color(g));
                if let Some((v, c)) = self.engine.vitals_out.breathing {
                    ui.label(RichText::new(format!("breathing: {v:.0}/min ({:.0}%), measured from sound", c * 100.0)).color(g));
                }
                if let Some((v, c)) = self.engine.vitals_out.heart {
                    ui.label(RichText::new(format!("heart: {v:.0} bpm, experimental ({:.0}%)", c * 100.0)).color(g));
                }
                if let Some(r) = &self.engine.vitals_out.reason {
                    ui.label(RichText::new(format!("breathing / heart: -- ({r})")).color(g));
                }
            }
        });
    }

    fn central(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::WHITE)).show(ctx, |ui| {
            if !self.mapped() {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() / 2.0 - 30.0);
                    if self.wizard {
                        return;
                    }
                    if ui.add_sized([220.0, 56.0], egui::Button::new(RichText::new("Map this house").size(20.0))).clicked() {
                        if self.house.is_none() {
                            if let Some(s) = &self.store {
                                match s.create_house("Home") {
                                    Ok(h) => {
                                        self.state.active_house = Some(h.id.clone());
                                        let _ = s.save_state(&self.state);
                                        self.house = Some(h);
                                        self.refresh_houses();
                                    }
                                    Err(e) => self.status = format!("Could not create house: {e}"),
                                }
                            }
                        }
                        if self.house.is_some() {
                            self.wizard = true;
                        }
                    }
                    if !self.status.is_empty() {
                        ui.label(&self.status);
                    }
                });
                return;
            }
            let rect = ui.available_rect_before_wrap();
            let (resp, painter) = ui.allocate_painter(rect.size(), Sense::click_and_drag());
            let nfl = self.house.as_ref().unwrap().floors.len();
            let fi = self.floor_idx.min(nfl - 1);
            if self.paused {
                painter.text(rect.left_top() + egui::vec2(8.0, 8.0), Align2::LEFT_TOP, "Paused", FontId::proportional(14.0), Color32::from_rgb(170, 50, 40));
            }
            if self.stacked && !self.view3d {
                self.view3d = true;
            }

            if self.view3d {
                if resp.dragged() {
                    let dl = resp.drag_delta();
                    self.cam.yaw -= dl.x * 0.008;
                    self.cam.elev = (self.cam.elev + dl.y * 0.006).clamp(0.3, std::f32::consts::FRAC_PI_2);
                }
                if resp.hovered() {
                    let sc = ui.input(|i| i.smooth_scroll_delta.y);
                    if sc != 0.0 {
                        self.cam.zoom = (self.cam.zoom * (1.0 + sc * 0.002)).clamp(0.4, 4.0);
                    }
                }
                let region = self.view_region();
                let mut click: Option<(f32, f32)> = None;
                let mut pick_floor: Option<usize> = None;
                {
                    let h = self.house.as_ref().unwrap();
                    let mut order: Vec<usize> = (0..nfl).collect();
                    order.sort_by_key(|i| h.floors[*i].level);
                    let drawn: Vec<usize> = if self.stacked { order } else { vec![fi] };
                    let store: Vec<(usize, Vec<Barrier>, Vec<Class>)> = drawn
                        .iter()
                        .map(|&i| {
                            let bars = if !self.show_barriers { vec![] } else if i == fi { self.derived.barriers.as_ref().and_then(|b| b.as_ref().ok()).cloned().unwrap_or_default() } else { detect_barriers(&h.floors[i]).unwrap_or_default() };
                            let cls = if i == fi { self.derived.classes.clone() } else { vec![Class::Unknown; h.floors[i].openings.len()] };
                            (i, bars, cls)
                        })
                        .collect();
                    let items: Vec<view3d::FloorItem> = store
                        .iter()
                        .map(|(i, b, c)| view3d::FloorItem {
                            name: &h.floors[*i].name,
                            data: PlanData {
                                floor: &h.floors[*i],
                                barriers: b,
                                classes: c,
                                fix: if *i == fi && h.floors[*i].computer.is_none() { self.derived.fix.as_ref().filter(|f| f.floor_index == fi) } else { None },
                                blob: if *i == fi { self.blob_for(fi) } else { None },
                                selected_opening: if *i == fi { self.selected_opening.as_deref() } else { None },
                                objects: if self.show_layout { &h.floors[*i].objects } else { &[] },
                                walls: if self.show_layout { &h.floors[*i].walls } else { &[] },
                                selected_object: if *i == fi { self.selected_object.as_deref() } else { None },
                                computer: h.floors[*i].computer,
                                aps: if self.show_aps && *i == fi { &self.derived.ap_fits } else { &[] },
                                detail: true,
                                coverage: None,
                                peers: &[],
                                labels: !self.stacked,
                            },
                        })
                        .collect();
                    let sel_rank = drawn.iter().position(|i| *i == fi).unwrap_or(0);
                    let proj = view3d::render(&painter, rect, &self.cam, &items, self.stacked, sel_rank, region);
                    if let Some((wx, wy)) = self.wall_start {
                        painter.circle_stroke(proj.p(wx, wy, 0.0), 6.0, st(2.0, Color32::from_rgb(40, 110, 220)));
                    }
                    if let Some(c) = &self.capture {
                        let z0 = if self.stacked { sel_rank as f32 * view3d::FLOOR_GAP } else { 0.0 };
                        painter.circle_stroke(proj.p(c.x, c.y, z0), 10.0, st(2.0, Color32::from_rgb(200, 120, 30)));
                    }
                    if resp.clicked() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            if self.stacked {
                                if let Some(rank) = view3d::hit_floor(&proj, drawn.len(), pos, region) {
                                    pick_floor = Some(drawn[rank]);
                                }
                            } else {
                                let (x, y) = proj.unproject(pos, 0.0);
                                let (x, y) = ((x * 2.0).round() / 2.0, (y * 2.0).round() / 2.0);
                                if (region.0..=region.1).contains(&x) && (region.2..=region.3).contains(&y) {
                                    click = Some((x, y));
                                }
                            }
                        }
                    }
                }
                if let Some(i) = pick_floor {
                    self.floor_idx = i;
                    self.stacked = false;
                    self.selected_opening = None;
                }
                if let Some((x, y)) = click {
                    self.click_plan(x, y);
                }
                painter.text(rect.right_bottom() + egui::vec2(-8.0, -6.0), Align2::RIGHT_BOTTOM, "drag to rotate, scroll to zoom", FontId::proportional(10.0), Color32::from_gray(160));
                return;
            }

            // Top view: flat plan, best for mapping
            let h = self.house.as_ref().unwrap();
            // while mapping the whole grid stays visible; otherwise the view fits what has been measured or placed
            let reg = if self.guided_since.is_some() { (0.0, GRID_W, 0.0, GRID_H) } else { self.view_region() };
            let s = (rect.width() / (reg.1 - reg.0)).min(rect.height() / (reg.3 - reg.2)) * 0.96;
            let origin = rect.center() - egui::vec2((reg.0 + reg.1) / 2.0 * s, (reg.2 + reg.3) / 2.0 * s);
            let map = move |x: f32, y: f32| origin + egui::vec2(x * s, y * s);
            draw_grid(&painter, &map);
            let fix = if h.floors[fi].computer.is_none() { self.derived.fix.as_ref().filter(|f| f.floor_index == fi) } else { None };
            let blob = self.blob_for(fi);
            let empty = vec![];
            let bars = if self.show_barriers { self.derived.barriers.as_ref().and_then(|b| b.as_ref().ok()).unwrap_or(&empty) } else { &empty };
            let cov_grid = if self.show_coverage { self.coverage_grid(fi) } else { None };
            let team_marks: Vec<(String, f32, f32)> = self.team_peers(fi).0.into_iter().map(|p| (p.name, p.x, p.y)).collect();
            draw_floor(&painter, &map, s, &PlanData { coverage: cov_grid.as_ref(), peers: &team_marks, floor: &h.floors[fi], barriers: bars, classes: &self.derived.classes, fix, blob, selected_opening: self.selected_opening.as_deref(), objects: if self.show_layout { &h.floors[fi].objects } else { &[] }, walls: if self.show_layout { &h.floors[fi].walls } else { &[] }, selected_object: self.selected_object.as_deref(), computer: h.floors[fi].computer, aps: if self.show_aps { &self.derived.ap_fits } else { &[] }, detail: true, labels: true });
            if let Some((wx, wy)) = self.wall_start {
                painter.circle_stroke(map(wx, wy), 6.0, st(2.0, Color32::from_rgb(40, 110, 220)));
            }
            if let Some(c) = &self.capture {
                painter.circle_stroke(map(c.x, c.y), 9.0, st(2.0, Color32::from_rgb(200, 120, 30)));
            }
            if resp.clicked() {
                if let Some(p) = resp.interact_pointer_pos() {
                    let (x, y) = (((p.x - origin.x) / s * 2.0).round() / 2.0, ((p.y - origin.y) / s * 2.0).round() / 2.0);
                    if (0.0..=GRID_W).contains(&x) && (0.0..=GRID_H).contains(&y) {
                        self.click_plan(x, y);
                    }
                }
            }
        });
    }

    /// The part of the grid shown as the 3D floor plate: the measured area plus a margin, or the whole grid when nothing is measured yet.
    fn view_region(&self) -> view3d::Region {
        let full = (0.0, GRID_W, 0.0, GRID_H);
        let Some(h) = &self.house else { return full };
        let mut pts: Vec<(f32, f32)> = vec![];
        for f in &h.floors {
            pts.extend(f.spots.iter().map(|s| (s.x, s.y)));
            pts.extend(f.openings.iter().map(|o| (o.x, o.y)));
            pts.extend(f.room_scans.iter().map(|r| (r.x, r.y)));
            pts.extend(f.objects.iter().map(|o| (o.x, o.y)));
            for w in &f.walls {
                pts.push(w.a);
                pts.push(w.b);
            }
        }
        if pts.is_empty() {
            return full;
        }
        let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for (x, y) in pts {
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
        }
        let fit = |lo: f32, hi: f32, min_len: f32, max: f32| -> (f32, f32) {
            let (mut a, mut b) = (lo - 3.0, hi + 3.0);
            if b - a < min_len {
                let c = (a + b) / 2.0;
                a = c - min_len / 2.0;
                b = c + min_len / 2.0;
            }
            if a < 0.0 {
                b -= a;
                a = 0.0;
            }
            if b > max {
                a -= b - max;
                b = max;
            }
            (a.max(0.0).floor(), b.min(max).ceil())
        };
        let (xa, xb) = fit(x0, x1, 14.0, GRID_W);
        let (ya, yb) = fit(y0, y1, 10.0, GRID_H);
        (xa, xb, ya, yb)
    }

    /// Measurements of the movement being sensed right now, for telling people from pets.
    /// Link disturbance for every network: from the scans, with the connected router's quick readings taking over for it.
    fn weights_now(&self) -> std::collections::HashMap<String, f32> {
        let mut w = self.derived.link_weights.clone();
        if let Some((b, x)) = self.engine.fast_weight() {
            w.insert(b, x);
        }
        w
    }

    fn movement_features(&self) -> Option<Features> {
        let (_, size, speed) = self.engine.mover?;
        let c = match &self.engine.sound_motion {
            SoundMotion::Moving(c, _) => *c,
            _ => return None,
        };
        let weights = self.weights_now();
        let wsum: f32 = weights.values().sum();
        Some(Features { size_db: Some(size), speed_mps: speed, wifi_ratio: if weights.is_empty() { None } else { Some(wsum / c.max(0.05)) } })
    }

    fn current_who(&self) -> Option<Verdict> {
        let f = self.movement_features()?;
        let h = self.house.as_ref()?;
        Some(who_verdict(&h.motion_samples, &h.movers, &f))
    }

    /// Saves every stretch of movement as one example, with no tapping, so the app can find the natural groups of movers.
    fn track_episode(&mut self) {
        match self.movement_features() {
            Some(f) => {
                let now = std::time::Instant::now();
                let e = self.episode.get_or_insert_with(|| Episode { start: now, last: now, sizes: vec![], speeds: vec![], ratios: vec![] });
                e.last = now;
                e.sizes.extend(f.size_db);
                e.speeds.extend(f.speed_mps);
                e.ratios.extend(f.wifi_ratio);
            }
            None => {
                if self.episode.as_ref().map_or(false, |e| e.last.elapsed().as_secs() >= 3) {
                    let e = self.episode.take().unwrap();
                    let med = |mut v: Vec<f32>| -> Option<f32> {
                        if v.is_empty() {
                            return None;
                        }
                        v.sort_by(|a, b| a.total_cmp(b));
                        Some(v[v.len() / 2])
                    };
                    if e.last.duration_since(e.start).as_secs() >= 4 && e.sizes.len() >= 6 {
                        if let Some(h) = &mut self.house {
                            h.movers.push(MoverSample { at_unix: now_unix(), size_db: med(e.sizes), speed_mps: med(e.speeds), wifi_ratio: med(e.ratios) });
                            while h.movers.len() > 400 {
                                h.movers.remove(0);
                            }
                        }
                        self.save();
                    }
                }
            }
        }
    }

    /// The movement / breathing cloud for floor `fi`: a probability map built from the Wi-Fi links that are being
    /// disturbed and the sound distance. With little evidence it falls back to a ring at the sound distance.
    /// Where the movement is on this floor: the newest guess, smoothed over time. A distance ring (sound only) is shown
    /// as it is, because a ring is not a place that can be followed.
    fn blob_for(&self, fi: usize) -> Option<Blob> {
        let raw = self.blob_raw(fi);
        let mut tracks = self.tracks.borrow_mut();
        let tracker = tracks.entry(fi).or_default();
        let obs: Option<&[(f32, f32, f32)]> = match &raw {
            Some(b) if b.ring.is_none() => Some(&b.cells[..]),
            _ => None,
        };
        let tracked = tracker.step(now_ms(), obs).cloned();
        match (raw, tracked) {
            (Some(mut b), Some(t)) if b.ring.is_none() => {
                b.x = t.cx;
                b.y = t.cy;
                b.radius_m = t.spread_m;
                b.cells = t.cells;
                Some(b)
            }
            (raw, _) => raw,
        }
    }

    fn blob_raw(&self, fi: usize) -> Option<Blob> {
        let h = self.house.as_ref()?;
        let fl = h.floors.get(fi)?;
        let (l, lsig) = match fl.computer {
            Some(p) => (p, 0.3),
            None => {
                // once the computer is marked on a floor, movement is only located on that floor
                if h.floors.iter().any(|f| f.computer.is_some()) {
                    return None;
                }
                let f = self.derived.fix.as_ref().filter(|f| f.floor_index == fi)?;
                ((f.x, f.y), f.radius_m)
            }
        };
        let v = &self.engine.vitals_out;
        let wifi_moving = matches!(self.effective_movement(), Movement::Moving(_));
        let (sound_range, kind, _conf) = match &self.engine.sound_motion {
            SoundMotion::Moving(c, r) => (Some(*r), "movement", *c),
            _ if v.breathing.is_some() || v.heart.is_some() => (v.range_m, "periodic motion (possible breathing)", v.breathing.or(v.heart).map_or(0.1, |b| b.1)),
            _ if wifi_moving => (None, "movement (Wi-Fi only)", 0.3),
            _ => return None,
        };
        let weights = self.weights_now();
        // a person is inside the mapped area, so the part of a sound-distance ring outside it is dropped
        let est = personloc::estimate_within(l, lsig, &self.derived.ap_fits, &weights, sound_range, self.view_region(), mapped_area(fl))
            .or_else(|| personloc::estimate(l, lsig, &self.derived.ap_fits, &weights, sound_range, self.view_region()))?;
        // linked devices on this plan that also hear it: where the distance circles cross is the place
        let team_fix = sound_range.and_then(|r| {
            let (tp, _) = self.team_peers(fi);
            let rings: Vec<analysis::team::Ring> = std::iter::once(analysis::team::Ring { x: l.0, y: l.1, range: r }).chain(tp.iter().filter_map(|p| p.ring.map(|rr| analysis::team::Ring { x: p.x, y: p.y, range: rr }))).collect();
            let prior = if est.ring_m.is_none() { Some((est.cx, est.cy, est.spread_m)) } else { None };
            analysis::team::fuse(&rings, self.view_region(), mapped_area(fl), prior).filter(|f| !f.ambiguous)
        });
        let (ex, ey, espread, ecells, ering) = match &team_fix {
            Some(f) => (f.x, f.y, f.spread_m, f.cells.clone(), None),
            None => (est.cx, est.cy, est.spread_m, est.cells.clone(), est.ring_m),
        };
        let (who, height, figure) = match self.current_who() {
            Some(Verdict { who: Who::Person(c), basis }) => (format!("likely person: {basis}, {:.0}%", c * 100.0), 1.8, Figure::Person),
            Some(Verdict { who: Who::Pet(c), basis }) => (format!("likely pet: {basis}, {:.0}%", c * 100.0), 0.5, Figure::Pet),
            Some(Verdict { who: Who::Other(c), basis }) => (format!("likely something else: {basis}, {:.0}%", c * 100.0), 1.0, Figure::Cloud),
            _ => ("person, pet or air flow: unknown".to_string(), 1.2, Figure::Cloud),
        };
        // a symbol at a point would claim more than a spread-out estimate can support: show just the area then
        let (figure, who) = if ering.is_some() || espread > 2.5 { (Figure::Cloud, format!("{who}; area only, too spread out for a spot")) } else { (figure, who) };
        let sources = match (est.wifi_links, sound_range.is_some()) {
            _ if team_fix.is_some() => format!("sound distances from {} devices", team_fix.as_ref().map_or(0, |f| f.devices)),
            (0, _) => "sound".to_string(),
            (n, true) => format!("{n} Wi-Fi links + sound"),
            (n, false) => format!("{n} Wi-Fi links"),
        };
        Some(Blob { figure, x: ex, y: ey, radius_m: espread, confidence: if team_fix.is_some() { 0.8 } else { est.quality }, kind, who, height_m: height, ring: ering, cells: ecells, sources, breathing: v.breathing, heart: v.heart })
    }

    fn windows(&mut self, ctx: &egui::Context) {
        self.alerts_window(ctx);
        // Guided mapping wizard
        if self.wizard {
            egui::Window::new("Map this house").anchor(Align2::CENTER_CENTER, [0.0, 0.0]).collapsible(false).resizable(false).show(ctx, |ui| {
                ui.label("You will carry this computer around, stand in spots, and click each spot on a blank grid (1 square = 1 m). Takes about 5 minutes. Nothing is drawn until real measurements exist.");
                ui.add(egui::TextEdit::singleline(&mut self.wizard_floor).hint_text("name of the floor you are on (e.g. Ground)"));
                ui.horizontal(|ui| {
                    ui.label("level (0 = ground, -1 = basement, 1 = first floor...)");
                    ui.add(egui::DragValue::new(&mut self.wizard_level));
                });
                ui.checkbox(&mut self.wizard_sound, "Also scan this room with sound (ultrasound; may bother pets)");
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.wizard_floor.trim().is_empty(), egui::Button::new("Start")).clicked() {
                        if let Some(h) = &mut self.house {
                            h.floors.push(Floor { id: new_id(), name: self.wizard_floor.trim().into(), level: self.wizard_level, spots: vec![], openings: vec![], room_scans: vec![], objects: vec![], walls: vec![], computer: None });
                            h.sound_enabled = self.wizard_sound;
                            self.floor_idx = h.floors.len() - 1;
                        }
                        self.engine.audio_status = AudioStatus::Off;
                        self.save();
                        self.wizard = false;
                        self.tool = Tool::Spot;
                        self.view3d = false;
                        self.stacked = false;
                        self.guided_since = Some(std::time::Instant::now());
                        self.status.clear();
                    }
                    if ui.button("Cancel").clicked() {
                        self.wizard = false;
                    }
                });
            });
        }

        // Signals table (live, real)
        if self.show_signals {
            let mut open = true;
            egui::Window::new("Live Wi-Fi signals").open(&mut open).default_width(640.0).show(ctx, |ui| {
                ui.label(format!("backend: {}", self.engine.backend));
                if self.engine.last_scan.is_empty() {
                    ui.label("--  no measurements yet");
                    return;
                }
                let mut rows = self.engine.last_scan.clone();
                rows.sort_by_key(|o| std::cmp::Reverse(o.rssi_dbm.unwrap_or(i32::MIN)));
                egui_extras::TableBuilder::new(ui)
                    .striped(true)
                    .max_scroll_height(320.0)
                    .column(egui_extras::Column::auto().at_least(150.0))
                    .column(egui_extras::Column::auto().at_least(130.0))
                    .column(egui_extras::Column::auto().at_least(70.0))
                    .column(egui_extras::Column::auto().at_least(60.0))
                    .column(egui_extras::Column::remainder())
                    .header(20.0, |mut h| {
                        for t in ["SSID", "BSSID", "RSSI dBm", "Channel", "Freq MHz"] {
                            h.col(|ui| { ui.strong(t); });
                        }
                    })
                    .body(|body| {
                        body.rows(18.0, rows.len(), |mut r| {
                            let o = &rows[r.index()];
                            r.col(|ui| { ui.label(o.ssid.as_deref().unwrap_or("--")); });
                            r.col(|ui| { ui.label(&o.bssid); });
                            r.col(|ui| { ui.label(o.rssi_dbm.map_or("--".into(), |v| v.to_string())); });
                            r.col(|ui| { ui.label(o.channel.map_or("--".into(), |v| v.to_string())); });
                            r.col(|ui| { ui.label(o.frequency_mhz.map_or("--".into(), |v| v.to_string())); });
                        });
                    });
            });
            self.show_signals = open;
        }

        // Houses
        if self.show_houses {
            let mut open = true;
            egui::Window::new("Houses").open(&mut open).show(ctx, |ui| {
                ui.label("Each house has its own encrypted data and its own key.");
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_house_name).hint_text("new house name"));
                    if ui.add_enabled(!self.new_house_name.trim().is_empty(), egui::Button::new("Add house")).clicked() {
                        if let Some(s) = &self.store {
                            match s.create_house(&self.new_house_name) {
                                Ok(h) => {
                                    let id = h.id.clone();
                                    self.new_house_name.clear();
                                    self.refresh_houses();
                                    self.switch_house(&id);
                                }
                                Err(e) => self.status = format!("Could not create house: {e}"),
                            }
                        }
                    }
                });
                if self.house.is_some() {
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(&mut self.rename_buf).hint_text("rename current house to..."));
                        if ui.add_enabled(!self.rename_buf.trim().is_empty(), egui::Button::new("Rename")).clicked() {
                            if let Some(h) = &mut self.house {
                                h.name = self.rename_buf.trim().into();
                            }
                            self.rename_buf.clear();
                            self.save();
                            self.refresh_houses();
                        }
                    });
                    if ui.button("Delete current house").clicked() {
                        self.confirm = Some(Confirm::DeleteHouse);
                    }
                }
            });
            self.show_houses = open;
        }

        if self.show_settings {
            let mut open = true;
            egui::Window::new("Settings").open(&mut open).default_width(480.0).show(ctx, |ui| {
                self.settings_ui(ui);
            });
            self.show_settings = open;
        }

        if let Some(c) = self.confirm {
            let msg = match c {
                Confirm::DeleteHouse => "Delete this house and its encryption key? This cannot be undone.",
                Confirm::DeleteAll => "Delete ALL houses, keys and app data? This cannot be undone.",
                Confirm::Remap => "Remove all mapped spots and sound scans from this house so you can map it again? Floors, doors and windows stay.",
            };
            egui::Window::new("Are you sure?").anchor(Align2::CENTER_CENTER, [0.0, 0.0]).collapsible(false).resizable(false).show(ctx, |ui| {
                ui.label(msg);
                ui.horizontal(|ui| {
                    if ui.button("Yes").clicked() {
                        self.run_confirm(c);
                        self.confirm = None;
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm = None;
                    }
                });
            });
        }
    }

    fn run_confirm(&mut self, c: Confirm) {
        match c {
            Confirm::DeleteHouse => {
                if let (Some(s), Some(h)) = (&self.store, &self.house) {
                    if let Err(e) = s.delete_house(&h.id) {
                        self.status = format!("Delete failed: {e}");
                    }
                }
                self.house = None;
                self.refresh_houses();
                if let Some((id, _)) = self.houses.first().cloned() {
                    self.switch_house(&id);
                } else {
                    self.engine.clear_live();
                    self.state.active_house = None;
                }
            }
            Confirm::DeleteAll => {
                if let Some(s) = &self.store {
                    if let Err(e) = s.delete_all() {
                        self.status = format!("Delete failed: {e}");
                    }
                }
                self.house = None;
                self.houses.clear();
                self.state = AppState::default();
                self.consent_check = false;
                self.engine.clear_live();
                self.screen = Screen::Consent;
            }
            Confirm::Remap => {
                if let Some(h) = &mut self.house {
                    for f in &mut h.floors {
                        f.spots.clear();
                        f.room_scans.clear();
                    }
                    self.tool = Tool::Spot;
                    self.view3d = false;
                    self.guided_since = Some(std::time::Instant::now());
                }
                self.derived = Derived::default();
                self.save();
            }
        }
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        if let Some(h) = &mut self.house {
            let (mut w, mut s) = (h.wifi_enabled, h.sound_enabled);
            ui.checkbox(&mut w, "Wi-Fi sensing");
            ui.checkbox(&mut s, "Sound sensing (ultrasound; may bother pets)");
            let mut dirty = false;
            if w != h.wifi_enabled || s != h.sound_enabled {
                if s && !h.sound_enabled {
                    self.engine.audio_status = AudioStatus::Off; // allow a fresh self-test
                    self.engine.forget_selftest();
                }
                h.wifi_enabled = w;
                h.sound_enabled = s;
                dirty = true;
            }
            dirty |= ui.checkbox(&mut h.pet_safe, "Pet-safe mode (recommended)").changed();
            ui.label(RichText::new("Quieter chirps (about 10 dB lower), sound on only about a third of the time (90 s on, 150 s off), and sound scans only when you ask. This reduces exposure but cannot make ultrasound inaudible to dogs or cats, who hear well above 20 kHz. Quieter chirps can make the self-test fail on weak microphones.").small().color(Color32::from_gray(110)));
            dirty |= ui.checkbox(&mut h.quiet_hours, "Quiet hours: never play sound").changed();
            if h.quiet_hours {
                ui.horizontal(|ui| {
                    ui.label("from");
                    dirty |= ui.add(egui::DragValue::new(&mut h.quiet_start_hour).range(0..=23).suffix(":00")).changed();
                    ui.label("to");
                    dirty |= ui.add(egui::DragValue::new(&mut h.quiet_end_hour).range(0..=23).suffix(":00")).changed();
                    ui.label("(this computer's local time)");
                });
            }
            if dirty {
                self.save();
            }
            ui.horizontal(|ui| {
                if ui.button("Clear cache").on_hover_text("Forget the audio self-test result and live readings").clicked() {
                    if let Some(h) = &mut self.house {
                        h.cache = Default::default();
                    }
                    self.engine.clear_live();
                    self.engine.stop_audio();
                    self.engine.forget_selftest();
                    self.derived = Derived::default();
                    self.save();
                }
                if ui.button("Re-map this house").clicked() {
                    self.confirm = Some(Confirm::Remap);
                }
                if ui.button("Delete this house").clicked() {
                    self.confirm = Some(Confirm::DeleteHouse);
                }
            });
        }
        if ui.button("Delete all data").clicked() {
            self.confirm = Some(Confirm::DeleteAll);
        }
        ui.separator();
        self.link_settings_ui(ui);
        ui.separator();
        ui.label(RichText::new("Away mode").strong());
        let mut away_dirty = false;
        if let Some(h) = &mut self.house {
            egui::ComboBox::from_label("Sensitivity").selected_text(format!("{:?}", h.away.sensitivity)).show_ui(ui, |ui| {
                for s in [Sensitivity::Low, Sensitivity::Medium, Sensitivity::High] {
                    away_dirty |= ui.selectable_value(&mut h.away.sensitivity, s, format!("{s:?}")).changed();
                }
            });
            ui.horizontal(|ui| {
                ui.label("Time to leave after arming");
                away_dirty |= ui.add(egui::DragValue::new(&mut h.away.grace_secs).range(10..=900).suffix(" s")).changed();
            });
            ui.horizontal(|ui| {
                ui.label("Quiet period between alerts of the same kind");
                away_dirty |= ui.add(egui::DragValue::new(&mut h.away.cooldown_mins).range(1..=120).suffix(" min")).changed();
            });
            away_dirty |= ui.checkbox(&mut h.away.notify, "Desktop notifications (local only)").changed();
            away_dirty |= ui.checkbox(&mut h.away.ignore_pets, "Do not alert for movement the app is fairly sure is a pet (needs teaching first)").changed();
            ui.label(RichText::new("Higher sensitivity catches more but raises false alarms. Keep the computer on, plugged in and awake while armed.").small().color(Color32::from_gray(110)));
        }
        if away_dirty {
            self.save();
        }
        ui.separator();
        ui.label(RichText::new("Encrypted backup").strong());
        ui.add(egui::TextEdit::singleline(&mut self.backup_pass).password(true).hint_text("backup passphrase"));
        ui.horizontal(|ui| {
            let ok = !self.backup_pass.is_empty();
            if ui.add_enabled(ok && self.house.is_some(), egui::Button::new("Export current house...")).clicked() {
                if let Some(path) = rfd::FileDialog::new().set_file_name("house.hab").save_file() {
                    let id = self.house.as_ref().unwrap().id.clone();
                    self.status = match self.store.as_ref().unwrap().export_backup(&id, &self.backup_pass).and_then(|b| std::fs::write(&path, b).map_err(Into::into)) {
                        Ok(()) => "Backup written.".into(),
                        Err(e) => format!("Export failed: {e}"),
                    };
                }
            }
            if ui.add_enabled(ok, egui::Button::new("Import backup as new house...")).clicked() {
                if let Some(path) = rfd::FileDialog::new().pick_file() {
                    let r = std::fs::read(&path).map_err(storage::StoreError::from).and_then(|b| self.store.as_ref().unwrap().import_backup(&b, &self.backup_pass));
                    match r {
                        Ok(h) => {
                            let id = h.id.clone();
                            self.refresh_houses();
                            self.switch_house(&id);
                            self.status = "Backup imported as a new house.".into();
                        }
                        Err(e) => self.status = format!("Import failed: {e}"),
                    }
                }
            }
        });
        ui.label("The passphrase is not stored. You need it to read the backup again.");
        ui.separator();
        ui.label(RichText::new("Permissions status").strong());
        ui.label(format!("Keychain: {}", if self.store.is_some() { "working" } else { "unavailable" }));
        ui.label(format!("Wi-Fi backend: {}", self.engine.backend));
        match &self.engine.wifi_error {
            Some(e) => ui.colored_label(Color32::from_rgb(160, 60, 40), format!("Wi-Fi: {e}")),
            None => ui.label(if self.engine.last_scan.is_empty() { "Wi-Fi: no scan result yet" } else { "Wi-Fi: scans succeeding" }),
        };
        if ui.button("Check microphone and speaker").clicked() {
            self.engine.probe_audio();
        }
        if let Some(s) = &self.engine.audio_summary {
            ui.label(s);
        }
        ui.label(format!("Ultrasound self-test: {}", match &self.engine.audio_status {
            AudioStatus::Off => "not running".to_string(),
            AudioStatus::Disabled(r) => format!("failed. {r}"),
            AudioStatus::Testing(n) => format!("running ({n}/40)"),
            AudioStatus::Ready(s) => format!("passed ({s:.0} dB)"),
        }));
        if let Some(c) = self.house.as_ref().map(|h| &h.cache) {
            match (c.audio_self_test_snr_db, c.audio_sample_rate) {
                (Some(s), Some(r)) => ui.label(format!("Saved self-test result: {s:.0} dB at {r} Hz (cleared by Clear cache)")),
                _ => ui.label("Saved self-test result: none"),
            };
        }
        ui.label("macOS: Wi-Fi network names need Location permission; microphone needs Microphone permission.");
        ui.separator();
        ui.label(RichText::new("About and privacy").strong());
        ui.label("All data stays on this computer, encrypted (ChaCha20-Poly1305) with a per-house key in your OS keychain. By default the app makes no network connections. It has no accounts and no telemetry. If you turn on linking, it talks only to your own paired devices on your home network, never to the internet. It contains no fake or sample data: what is shown comes from real measurements or from things you placed. Unknown values show as -- or dashed.");
        if let Some(s) = &self.store {
            ui.label(format!("Data folder: {}", s.data_dir().display()));
        }
    }
}


fn fmt_time(unix: u64) -> String {
    chrono::DateTime::from_timestamp(unix as i64, 0).map_or("?".to_string(), |d| d.with_timezone(&chrono::Local).format("%b %d %H:%M").to_string())
}

impl App {
    fn arm(&mut self) {
        self.arm_ex(false, None);
    }

    /// `from_peer`: the command came from a linked device, so it is not sent on again.
    fn arm_ex(&mut self, from_peer: bool, grace_ms: Option<u64>) {
        let Some(h) = &self.house else { return };
        if self.paused {
            self.status = "Resume sensing before arming.".into();
            return;
        }
        if !h.wifi_enabled {
            self.status = "Turn Wi-Fi sensing on in Settings before arming.".into();
            return;
        }
        let grace = grace_ms.unwrap_or(h.away.grace_secs as u64 * 1000);
        let share = h.link.share_arming;
        self.away.arm(now_ms(), grace);
        self.events_seen = self.engine.events.len();
        self.banner = None;
        self.health_notified = false;
        if let Some(h) = &mut self.house {
            h.away_armed = true;
        }
        self.state.heartbeat_unix = now_unix();
        if let Some(s) = &self.store {
            let _ = s.save_state(&self.state);
        }
        self.save();
        self.status = "Arming: leave now. Alerts start when the countdown ends.".into();
        if !from_peer && share {
            self.linkrt.send(link::Msg::Arm { grace_secs: (grace / 1000) as u32 });
        }
    }

    fn disarm(&mut self) {
        self.disarm_ex(false);
    }

    fn disarm_ex(&mut self, from_peer: bool) {
        let share = self.house.as_ref().map_or(false, |h| h.link.share_arming);
        if !from_peer && share {
            self.linkrt.send(link::Msg::Disarm);
        }
        self.away.disarm();
        self.health_msg = None;
        self.health_notified = false;
        if let Some(h) = &mut self.house {
            h.away_armed = false;
        }
        self.save();
        self.status = "Away mode is off.".into();
    }

    fn notify(&self, ctx: &egui::Context, title: &str, body: &str) {
        if self.house.as_ref().map_or(true, |h| h.away.notify) {
            let (t, b) = (title.to_string(), body.to_string());
            std::thread::spawn(move || {
                let _ = notify_rust::Notification::new().summary(&t).body(&b).show();
            });
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Critical));
    }

    fn add_alert(&mut self, ctx: &egui::Context, kind: &str, summary: &str, evidence: Vec<String>, confidence: f32) {
        self.add_alert_ex(ctx, kind, summary, evidence, confidence, false);
    }

    /// `quiet` records the alert in the log without a banner or notification (used for ignored pets).
    fn add_alert_ex(&mut self, ctx: &egui::Context, kind: &str, summary: &str, evidence: Vec<String>, confidence: f32, quiet: bool) {
        let Some(h) = &mut self.house else { return };
        h.alerts.push(AlertRecord { id: new_id(), at_unix: now_unix(), kind: kind.into(), summary: summary.into(), evidence, confidence, label: None, seen: quiet });
        while h.alerts.len() > 500 {
            h.alerts.remove(0);
        }
        self.save();
        if !quiet && kind != "linked" {
            self.share_alert(kind, summary, confidence);
        }
        if !quiet {
            self.banner = Some(format!("{summary} ({})", fmt_time(now_unix())));
            self.notify(ctx, "Home awareness", summary);
        }
    }

    fn health_problem(&self) -> Option<String> {
        if self.paused {
            return Some("Sensing is paused: your home is NOT being monitored.".into());
        }
        let h = self.house.as_ref()?;
        if !h.wifi_enabled {
            return Some("Wi-Fi sensing is off in Settings: Away mode cannot watch the house.".into());
        }
        if let Some(t) = self.engine.err_since {
            if t.elapsed().as_secs() >= 20 {
                return Some(format!("Wi-Fi scanning is failing ({}): your home is NOT being monitored.", self.engine.wifi_error.clone().unwrap_or_default()));
            }
        }
        match self.engine.last_scan_ok {
            Some(t) if t.elapsed().as_secs() > 90 => Some(format!("No fresh Wi-Fi readings for {} s: your home may not be monitored.", t.elapsed().as_secs())),
            None => {
                let armed = self.away.armed_at().map_or(0, |a| now_ms().saturating_sub(a));
                if armed > 60_000 { Some("No Wi-Fi readings have arrived yet: your home is NOT being monitored.".into()) } else { None }
            }
            _ => None,
        }
    }

    /// Runs every frame: records gaps, checks health, and turns live readings into alerts while armed.
    fn tick_security(&mut self, ctx: &egui::Context) {
        let wall = std::time::SystemTime::now();
        let gap = wall.duration_since(self.last_tick).map_or(0, |d| d.as_secs());
        self.last_tick = wall;
        let now = now_ms();
        if self.away.phase(now) == Phase::Disarmed {
            return;
        }
        if let Some((a, b)) = self.restore_gap.take() {
            self.add_alert(ctx, "monitoring-gap", "Monitoring was interrupted", vec![format!("Away mode was armed, but the app was not running from {} to {}", fmt_time(a), fmt_time(b))], 1.0);
        }
        if gap > 60 {
            self.add_alert(ctx, "monitoring-gap", "Monitoring was interrupted", vec![format!("The app was not running for about {} min (computer asleep or app frozen)", gap / 60)], 1.0);
        }
        if self.last_heartbeat.elapsed().as_secs() >= 30 {
            self.last_heartbeat = std::time::Instant::now();
            self.state.heartbeat_unix = now_unix();
            if let Some(s) = &self.store {
                let _ = s.save_state(&self.state);
            }
        }
        // health: never silently stop protecting
        self.health_msg = self.health_problem();
        if let Some(msg) = self.health_msg.clone() {
            if !self.health_notified {
                self.health_notified = true;
                self.add_alert(ctx, "monitoring-problem", "Away mode is not protecting your home", vec![msg], 1.0);
            }
            return;
        }
        self.health_notified = false;

        // classes of every trained door/window on every floor, refreshed when a new scan arrives
        if self.away_classes_scan != self.engine.live.scans {
            self.away_classes_scan = self.engine.live.scans;
            let stats = self.engine.live.stats_between(now.saturating_sub(120_000), now);
            self.away_classes = self.house.as_ref().map_or(vec![], |h| {
                h.floors.iter().flat_map(|f| f.openings.iter().map(|o| (o.id.clone(), o.label.clone().unwrap_or_else(|| if o.kind == OpeningKind::Door { "Door".into() } else { "Window".into() }), classify(o, &stats)))).collect()
            });
        }
        let start = self.events_seen.min(self.engine.events.len());
        let new_events = self.engine.events[start..].to_vec();
        self.events_seen = self.engine.events.len();
        let sound_on = self.house.as_ref().map_or(false, |h| h.sound_enabled) && !self.muted;
        let ops: Vec<OpeningState> = self.away_classes.iter().map(|(id, name, c)| OpeningState { id, name, class: *c }).collect();
        let settings = self.house.as_ref().map(|h| h.away.clone()).unwrap_or_default();
        let mv_now = self.effective_movement();
        let alerts = self.away.update(
            &Inputs { now_ms: now, scan_seq: self.engine.live.scans, movement: &mv_now, new_changes: &new_events, sound_ready: sound_on && matches!(self.engine.audio_status, AudioStatus::Ready(_)), sound: &self.engine.sound_motion, openings: &ops },
            &settings,
        );
        let who = self.current_who();
        let ignore_pets = settings.ignore_pets;
        for a in alerts {
            let mut summary = a.summary.clone();
            let mut quiet = false;
            if a.kind == "movement" || a.kind == "sound-motion" {
                match who.as_ref().map(|v| (&v.who, v.basis)) {
                    // only movement you have taught it about is ever ignored; a guess from size never silences an alert
                    Some((Who::Pet(c), "taught")) if ignore_pets && *c >= 0.7 => {
                        quiet = true;
                        summary = format!("{summary} (likely pet, ignored)");
                    }
                    Some((Who::Pet(c), b)) => summary = format!("{summary} (likely pet: {b}, {:.0}%)", c * 100.0),
                    Some((Who::Person(c), b)) => summary = format!("{summary} (likely person: {b}, {:.0}%)", c * 100.0),
                    _ => {}
                }
            }
            self.add_alert_ex(ctx, a.kind, &summary, a.evidence, a.confidence, quiet);
        }
    }

    fn protection_summary(&self) -> String {
        let mv = match &self.engine.movement {
            analysis::monitor::Movement::Unknown(_) => "Wi-Fi movement: still learning, NOT protecting yet",
            _ => "Wi-Fi movement: watching",
        };
        let snd = match (self.house.as_ref().map_or(false, |h| h.sound_enabled), &self.engine.audio_status) {
            (false, _) => "sound: off".to_string(),
            (true, AudioStatus::Ready(_)) => "sound motion: watching".to_string(),
            (true, _) => "sound motion: not ready".to_string(),
        };
        let trained = self.away_classes.iter().filter(|(_, _, c)| !matches!(c, analysis::openings::Class::Unknown)).count();
        let total: usize = self.house.as_ref().map_or(0, |h| h.floors.iter().map(|f| f.openings.len()).sum());
        format!("{mv} | lasting changes: watching | {snd} | doors/windows: {trained} of {total} readable")
    }

    fn banner_panel(&mut self, ctx: &egui::Context) {
        let phase = self.away.phase(now_ms());
        if phase == Phase::Disarmed && self.banner.is_none() {
            return;
        }
        let (alert, health) = (self.banner.clone(), self.health_msg.clone());
        egui::TopBottomPanel::top("banner").frame(egui::Frame::new().fill(Color32::from_rgb(250, 246, 240)).inner_margin(8.0)).show(ctx, |ui| {
            if let Some(a) = alert {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("ALERT: {a}")).color(Color32::from_rgb(190, 40, 40)).strong());
                    if ui.button("View alerts").clicked() {
                        self.alerts_open = true;
                    }
                    if ui.button("Dismiss").clicked() {
                        self.banner = None;
                    }
                });
            }
            if let Some(h) = health {
                ui.label(RichText::new(h).color(Color32::from_rgb(180, 90, 20)).strong());
            }
            match phase {
                Phase::Arming(left) => {
                    ui.label(RichText::new(format!("Arming: leave now. Alerts start in {} s. Doors and windows that are open now will not trigger alerts.", left / 1000 + 1)).color(Color32::from_gray(90)));
                }
                Phase::Armed => {
                    let since = self.away.armed_at().map_or(0, |a| a / 1000);
                    ui.label(RichText::new(format!("Armed since {}. {}", fmt_time(since), self.protection_summary())).color(Color32::from_rgb(30, 120, 70)));
                }
                Phase::Disarmed => {}
            }
        });
    }

    fn alerts_window(&mut self, ctx: &egui::Context) {
        if !self.alerts_open {
            return;
        }
        let mut open = true;
        let mut label_change: Option<(String, Option<AlertLabel>)> = None;
        let mut clear = false;
        egui::Window::new("Alerts").open(&mut open).default_width(520.0).default_height(460.0).show(ctx, |ui| {
            let Some(h) = &self.house else { return };
            let (total, real, fals) = (h.alerts.len(), h.alerts.iter().filter(|a| a.label == Some(AlertLabel::Real)).count(), h.alerts.iter().filter(|a| matches!(a.label, Some(AlertLabel::FalseAlarm(_)))).count());
            ui.label(RichText::new(format!("{total} alerts: {real} marked real, {fals} marked false, {} not yet judged. Marking them lets you see how reliable alerts are in your home.", total - real - fals)).small().color(Color32::from_gray(100)));
            if ui.button("Clear alert history").clicked() {
                clear = true;
            }
            ui.separator();
            if h.alerts.is_empty() {
                ui.label("No alerts yet.");
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for a in h.alerts.iter().rev() {
                    ui.group(|ui| {
                        ui.label(RichText::new(format!("{}  {}", fmt_time(a.at_unix), a.summary)).strong());
                        ui.label(RichText::new(format!("type: {}   confidence: {:.0}%", a.kind, a.confidence * 100.0)).small().color(Color32::from_gray(110)));
                        for e in &a.evidence {
                            ui.label(RichText::new(format!("- {e}")).small());
                        }
                        match &a.label {
                            Some(AlertLabel::Real) => {
                                ui.label("You marked this: real event");
                            }
                            Some(AlertLabel::FalseAlarm(why)) => {
                                ui.label(format!("You marked this: false alarm ({why})"));
                            }
                            None => {
                                ui.horizontal(|ui| {
                                    if ui.small_button("Real event").clicked() {
                                        label_change = Some((a.id.clone(), Some(AlertLabel::Real)));
                                    }
                                    ui.label("False alarm:");
                                    for why in ["pet", "fan or AC", "family", "other"] {
                                        if ui.small_button(why).clicked() {
                                            label_change = Some((a.id.clone(), Some(AlertLabel::FalseAlarm(why.into()))));
                                        }
                                    }
                                });
                            }
                        }
                    });
                }
            });
        });
        let mut changed = clear || label_change.is_some();
        if let Some(h) = &self.house {
            changed |= h.alerts.iter().any(|a| !a.seen);
        }
        if let Some(h) = &mut self.house {
            for a in &mut h.alerts {
                a.seen = true;
            }
            if let Some((id, lab)) = label_change {
                if let Some(a) = h.alerts.iter_mut().find(|a| a.id == id) {
                    a.label = lab;
                }
            }
            if clear {
                h.alerts.clear();
            }
        }
        if changed {
            self.save();
        }
        self.alerts_open = open;
    }

    fn object_panel(&mut self, ctx: &egui::Context) {
        let Some(id) = self.selected_object.clone() else { return };
        let fi = self.floor_idx;
        let Some(o) = self.house.as_ref().and_then(|h| h.floors.get(fi)).and_then(|f| f.objects.iter().find(|o| o.id == id).cloned()) else { return };
        let mut e = o.clone();
        let mut label = e.label.clone().unwrap_or_default();
        let mut delete = false;
        let mut dup = false;
        egui::SidePanel::right("object").exact_width(240.0).frame(egui::Frame::new().fill(Color32::WHITE).inner_margin(8.0)).show(ctx, |ui| {
            ui.label(RichText::new(format!("{} (placed by you)", o.kind.name())).strong());
            ui.add(egui::TextEdit::singleline(&mut label).hint_text("name (optional)"));
            ui.horizontal(|ui| {
                ui.label("width");
                ui.add(egui::DragValue::new(&mut e.w).speed(0.05).range(0.1..=8.0).suffix(" m"));
            });
            ui.horizontal(|ui| {
                ui.label("depth");
                ui.add(egui::DragValue::new(&mut e.d).speed(0.05).range(0.1..=8.0).suffix(" m"));
            });
            ui.horizontal(|ui| {
                ui.label("height");
                ui.add(egui::DragValue::new(&mut e.h).speed(0.05).range(0.05..=3.0).suffix(" m"));
            });
            ui.horizontal(|ui| {
                ui.label("rotation");
                ui.add(egui::DragValue::new(&mut e.rot_deg).speed(1.0).range(-360.0..=360.0).suffix(" deg"));
                if ui.small_button("-15").clicked() {
                    e.rot_deg -= 15.0;
                }
                if ui.small_button("+15").clicked() {
                    e.rot_deg += 15.0;
                }
            });
            ui.label("Move (0.5 m steps):");
            ui.horizontal(|ui| {
                if ui.small_button("left").clicked() {
                    e.x -= 0.5;
                }
                if ui.small_button("right").clicked() {
                    e.x += 0.5;
                }
                if ui.small_button("up").clicked() {
                    e.y -= 0.5;
                }
                if ui.small_button("down").clicked() {
                    e.y += 0.5;
                }
            });
            if ui.button("Move to next click").clicked() {
                self.tool = Tool::MoveObject;
            }
            ui.horizontal(|ui| {
                if ui.button("Duplicate").clicked() {
                    dup = true;
                }
                if ui.button("Delete").clicked() {
                    delete = true;
                }
            });
            ui.label(RichText::new("Furniture and walls are drawn only where you put them. The app cannot see them.").small().color(Color32::from_gray(110)));
        });
        e.label = if label.trim().is_empty() { None } else { Some(label) };
        if let Some(h) = &mut self.house {
            let objs = &mut h.floors[fi].objects;
            if delete {
                objs.retain(|x| x.id != id);
                self.selected_object = None;
            } else if dup {
                let mut c = e.clone();
                c.id = new_id();
                c.x += 0.5;
                c.y += 0.5;
                self.selected_object = Some(c.id.clone());
                objs.push(c);
            } else if let Some(slot) = objs.iter_mut().find(|x| x.id == id) {
                let changed = slot.w != e.w || slot.d != e.d || slot.h != e.h || slot.rot_deg != e.rot_deg || slot.x != e.x || slot.y != e.y || slot.label != e.label;
                if changed {
                    *slot = e;
                } else {
                    return;
                }
            }
        }
        self.save();
    }
}

fn main() -> eframe::Result {
    eframe::run_native(
        "Home awareness",
        eframe::NativeOptions {
            viewport: {
                let mut v = egui::ViewportBuilder::default().with_inner_size([1280.0, 780.0]).with_app_id("home-awareness");
                if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
                    v = v.with_icon(icon);
                }
                v
            },
            ..Default::default()
        },
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}


/// The part of a floor that has been mapped, plus 1 m all round. None while the map is too small to say where people can be.
fn mapped_area(f: &Floor) -> Option<(f32, f32, f32, f32)> {
    let mut pts: Vec<(f32, f32)> = f.spots.iter().map(|s| (s.x, s.y)).collect();
    pts.extend(f.openings.iter().map(|o| (o.x, o.y)));
    pts.extend(f.objects.iter().map(|o| (o.x, o.y)));
    for w in &f.walls {
        pts.push(w.a);
        pts.push(w.b);
    }
    if pts.len() < 6 {
        return None;
    }
    let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for (x, y) in pts {
        x0 = x0.min(x);
        x1 = x1.max(x);
        y0 = y0.min(y);
        y1 = y1.max(y);
    }
    if x1 - x0 < 4.0 || y1 - y0 < 3.0 {
        return None;
    }
    Some((x0 - 1.0, x1 + 1.0, y0 - 1.0, y1 + 1.0))
}


// ---------------------------------------------------------------- linking with other devices, and what this computer can watch
impl App {
    fn device_name(&self) -> String {
        match self.house.as_ref().map(|h| h.link.device_name.trim().to_string()) {
            Some(n) if !n.is_empty() => n,
            _ => "this computer".to_string(),
        }
    }

    fn share_alert(&self, kind: &str, summary: &str, confidence: f32) {
        if self.linkrt.running() {
            self.linkrt.send(link::Msg::Alert(link::AlertMsg { name: self.device_name(), kind: kind.into(), summary: summary.into(), confidence }));
        }
    }

    fn computer_floor(&self) -> Option<usize> {
        self.house.as_ref()?.floors.iter().position(|f| f.computer.is_some())
    }

    /// Where on floor `fi` this computer can watch.
    fn coverage_grid(&self, fi: usize) -> Option<analysis::coverage::Grid> {
        let h = self.house.as_ref()?;
        let fl = h.floors.get(fi)?;
        let laptop = fl.computer?;
        let area = mapped_area(fl)?;
        let mut g = analysis::coverage::grid(laptop, &self.derived.ap_fits, area, h.sound_enabled);
        // linked devices on the same plan watch their own parts too
        for p in self.team_peers(fi).0 {
            g.union_with(&analysis::coverage::grid((p.x, p.y), &self.derived.ap_fits, area, true));
        }
        Some(g)
    }

    /// Linked devices that use the same house plan and sit on floor `fi`, and the names of linked devices whose plan differs.
    fn team_peers(&self, fi: usize) -> (Vec<TeamPeer>, Vec<String>) {
        let (mut same, mut other) = (vec![], vec![]);
        let Some(h) = &self.house else { return (same, other) };
        let Some(fl) = h.floors.get(fi) else { return (same, other) };
        let fp = analysis::team::plan_fingerprint(&h.floors);
        for p in self.linkrt.peers.values().filter(|p| p.last.elapsed().as_secs() < 15) {
            let Some(s) = &p.status else { continue };
            match (&s.plan, &s.pos) {
                (Some(pf), Some((lvl, x, y))) if *pf == fp => {
                    if *lvl == fl.level {
                        same.push(TeamPeer { name: s.name.clone(), x: *x, y: *y, ring: if p.last.elapsed().as_secs() < 6 { s.ring_m } else { None } });
                    }
                }
                (Some(pf), _) if *pf != fp => other.push(s.name.clone()),
                _ => {}
            }
        }
        (same, other)
    }

    fn coverage_percent(&self) -> Option<f32> {
        let fi = self.computer_floor()?;
        let area = mapped_area(self.house.as_ref()?.floors.get(fi)?)?;
        Some(self.coverage_grid(fi)?.watched_percent(area))
    }

    /// "near the sofa", "near the bedroom door", or the name of the floor when nothing marked is close.
    fn place_near(&self, fi: usize, x: f32, y: f32) -> String {
        let Some(fl) = self.house.as_ref().and_then(|h| h.floors.get(fi)) else { return "somewhere in the house".into() };
        let mut best: Option<(f32, String)> = None;
        let mut consider = |px: f32, py: f32, name: String| {
            let d = (px - x).hypot(py - y);
            if d <= 2.5 && best.as_ref().map_or(true, |b| d < b.0) {
                best = Some((d, name));
            }
        };
        for o in &fl.openings {
            let name = o.label.clone().unwrap_or_else(|| format!("{:?}", o.kind).to_lowercase());
            consider(o.x, o.y, name);
        }
        for o in &fl.objects {
            let name = o.label.clone().unwrap_or_else(|| format!("{:?}", o.kind).to_lowercase());
            consider(o.x, o.y, name);
        }
        if let Some(c) = fl.computer {
            consider(c.0, c.1, "this computer".into());
        }
        match best {
            Some((_, n)) => format!("near {n} on {}", fl.name),
            None => format!("on {}", fl.name),
        }
    }

    /// House movement from the Wi-Fi: this device's own answer, plus what the linked devices' links show together.
    /// Several devices each seeing a little can together be convincing, which is how the watched area grows.
    fn effective_movement(&self) -> Movement {
        if let Some(t) = &self.team_wifi {
            if t.moving && !matches!(self.engine.movement, Movement::Moving(_)) {
                return Movement::Moving(t.confidence.max(0.5));
            }
        }
        self.engine.movement.clone()
    }

    fn link_status(&self) -> link::Status {
        let wifi = match &self.engine.movement {
            Movement::Moving(_) => 2,
            Movement::NoUnusualVariation(_) => 1,
            _ => 0,
        };
        let sound = match &self.engine.sound_motion {
            SoundMotion::Moving(..) => 2,
            SoundMotion::Still => 1,
            _ => 0,
        };
        let who = match self.current_who().map(|v| v.who) {
            Some(Who::Person(_)) => "person",
            Some(Who::Pet(_)) => "pet",
            Some(Who::Other(_)) => "other",
            _ => "unknown",
        };
        let fi = self.computer_floor().unwrap_or(self.floor_idx);
        let place = if wifi == 2 || sound == 2 { self.blob_for(fi).map(|b| self.place_near(fi, b.x, b.y).replace("this computer", &self.device_name())).unwrap_or_else(|| "somewhere in the house".into()) } else { String::new() };
        let plan = self.house.as_ref().map(|h| analysis::team::plan_fingerprint(&h.floors));
        let pos = self.computer_floor().and_then(|i| {
            let f = &self.house.as_ref()?.floors[i];
            f.computer.map(|c| (f.level, c.0, c.1))
        });
        let ring_m = match &self.engine.sound_motion {
            SoundMotion::Moving(_, r) => Some(*r),
            _ => None,
        };
        link::Status { name: self.device_name(), wifi, sound, who: who.into(), place, armed: self.away.phase(now_ms()) != Phase::Disarmed, covered_pct: self.coverage_percent(), plan, pos, ring_m }
    }

    fn link_tick(&mut self, ctx: &egui::Context) {
        let Some(l) = self.house.as_ref().map(|h| h.link.clone()) else { return };
        self.linkrt.sync(&l);
        self.linkrt.poll();
        if !self.linkrt.running() {
            self.team_wifi = None;
            return;
        }
        let st = self.link_status();
        self.linkrt.send_status(st);
        // share how disturbed this device's Wi-Fi links look, and combine them with the other devices'
        self.team_wifi = None;
        if l.share_plan {
            if let Some(key) = link::Key::from_hex(&l.key_hex) {
                let own = self.engine.wifi_link_readings(now_ms());
                self.linkrt.send_wifi_links(&key, &own);
                let (t, devices) = self.linkrt.team_wifi(&key, &own);
                if devices >= 2 {
                    self.team_wifi = Some(t);
                }
            }
        }
        self.sync_tick();
        for a in std::mem::take(&mut self.linkrt.alerts) {
            self.add_alert_ex(ctx, "linked", &format!("{}: {}", a.name, a.summary), vec![format!("Sent by your linked device '{}' ({})", a.name, a.kind)], a.confidence, false);
        }
        if let Some(cmd) = self.linkrt.arm_command.take() {
            if l.share_arming {
                match cmd {
                    Some(g) => self.arm_ex(true, Some(g as u64 * 1000)),
                    None => self.disarm_ex(true),
                }
            }
        }
    }

    /// Keep the house plan the same on all linked devices: the newest edited plan wins.
    fn sync_tick(&mut self) {
        let Some(h) = self.house.as_mut() else { return };
        let share = h.link.share_plan;
        let layout = storage::sync::has_layout(&h.floors);
        let fp = if layout { analysis::team::plan_fingerprint(&h.floors) } else { String::new() };
        let own_spots = h.floors.iter().map(|f| f.spots.iter().filter(|s| s.source.is_none()).count()).sum::<usize>();
        let key = format!("{fp}:{own_spots}");
        let mut dirty = false;
        if layout && key != h.plan_fp_seen {
            h.plan_fp_seen = key.clone();
            h.plan_rev = now_ms();
            dirty = true;
        }
        let rev = h.plan_rev;
        let name = if h.link.device_name.trim().is_empty() { "a linked device".to_string() } else { h.link.device_name.trim().to_string() };
        self.linkrt.set_local(if layout { rev } else { 0 }, &fp);
        if share && layout {
            if self.sync_key.as_ref() != Some(&(rev, fp.clone(), own_spots)) {
                let plan = storage::sync::export(&h.floors, &name, rev);
                if let Ok(bytes) = serde_json::to_vec(&plan) {
                    self.linkrt.set_offer(rev, &fp, &bytes);
                    self.sync_key = Some((rev, fp.clone(), own_spots));
                }
            }
        } else {
            self.linkrt.clear_offer();
            self.sync_key = None;
        }
        if dirty {
            self.save();
        }
        self.linkrt.tick_sync(share);
        if let Some((rev, bytes)) = self.linkrt.completed.take() {
            if share {
                if let Ok(plan) = serde_json::from_slice::<storage::sync::SharedPlan>(&bytes) {
                    if !plan.is_empty() && plan.rev == rev {
                        self.adopt_shared(plan);
                    }
                }
            }
        }
    }

    fn adopt_shared(&mut self, plan: storage::sync::SharedPlan) {
        let Some(h) = self.house.as_mut() else { return };
        if plan.rev <= h.plan_rev && storage::sync::has_layout(&h.floors) {
            return;
        }
        self.sync_undo = Some(h.floors.clone());
        let rep = storage::sync::merge(&mut h.floors, &plan);
        h.plan_rev = plan.rev;
        let fp = analysis::team::plan_fingerprint(&h.floors);
        let own = h.floors.iter().map(|f| f.spots.iter().filter(|s| s.source.is_none()).count()).sum::<usize>();
        h.plan_fp_seen = format!("{fp}:{own}");
        self.sync_note = format!("House plan updated from {}: {} floors added, {} of its Wi-Fi measurements taken. Undo is in Settings.", plan.origin, rep.floors_added, rep.spots_taken);
        self.status = self.sync_note.clone();
        self.sync_key = None;
        self.save();
        self.refresh_derived();
    }

    fn best_spot_tip(&self) -> String {
        let (Some(h), Some(fi)) = (self.house.as_ref(), self.computer_floor()) else { return "Mark where this computer is first.".into() };
        let fl = &h.floors[fi];
        let Some(area) = mapped_area(fl) else { return "Map more of the floor first (at least about 4 by 3 metres).".into() };
        let cur = self.coverage_percent().unwrap_or(0.0);
        let cands: Vec<(f32, f32)> = fl.spots.iter().map(|s| (s.x, s.y)).collect();
        match analysis::coverage::best_spot(&cands, &self.derived.ap_fits, area, area) {
            Some((p, pct)) if pct >= cur + 5.0 => format!("Moving the computer {} would watch about {pct:.0}% of the floor instead of {cur:.0}%. Then use Mark this computer. This is a guess.", self.place_near(fi, p.0, p.1)),
            _ => format!("Nowhere you mapped would watch clearly more than the {cur:.0}% it watches now. To watch more rooms, use another device in them."),
        }
    }

    fn link_settings_ui(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new("Link my other devices (optional)").strong());
        ui.label(RichText::new("Off by default. Use it only if you want several of your own devices to watch different rooms and share what they see. Only short summaries are shared (movement yes or no, who, roughly where, alerts, and Arm or Disarm). It stays on your home network: nothing goes to the internet, and any address that is not on your local network is refused. Everything is encrypted with a key that only your paired devices have.").small().color(Color32::from_gray(110)));
        let Some(h) = &mut self.house else { return };
        let mut dirty = false;
        let mut undone = false;
        dirty |= ui.checkbox(&mut h.link.enabled, "Link with my other devices").changed();
        if h.link.enabled {
            ui.horizontal(|ui| {
                ui.label("name of this device");
                dirty |= ui.add(egui::TextEdit::singleline(&mut h.link.device_name).hint_text("e.g. Kitchen laptop").desired_width(160.0)).changed();
                ui.label("port");
                dirty |= ui.add(egui::DragValue::new(&mut h.link.port).range(1024..=65000)).changed();
            });
            if link::Key::from_hex(&h.link.key_hex).is_none() {
                ui.label("Step 1. On ONE device, create a pairing code. On the others, type that code in.");
                if ui.button("Create a new pairing code").clicked() {
                    h.link.key_hex = link::Key::generate().to_hex();
                    dirty = true;
                }
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.link_code_input).hint_text("code from your other device").desired_width(300.0));
                    if ui.button("Use this code").clicked() {
                        match link::Key::from_code(&self.link_code_input) {
                            Some(k) => {
                                h.link.key_hex = k.to_hex();
                                self.link_code_input.clear();
                                dirty = true;
                            }
                            None => self.status = "That code is not right. Check it for typing mistakes.".into(),
                        }
                    }
                });
            } else {
                if let Some(k) = link::Key::from_hex(&h.link.key_hex) {
                    ui.label("Pairing code (type it on your other devices, and keep it private):");
                    ui.add(egui::Label::new(RichText::new(k.to_code()).monospace()).selectable(true));
                }
                ui.label("Step 2. Addresses of your other devices on this network, one per line (for example 192.168.1.20). One side is enough: the other learns the address when it hears from you.");
                if self.link_peers_text.is_empty() && !h.link.peers.is_empty() {
                    self.link_peers_text = h.link.peers.join("\n");
                }
                if ui.add(egui::TextEdit::multiline(&mut self.link_peers_text).desired_rows(2).desired_width(300.0)).changed() {
                    h.link.peers = self.link_peers_text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
                    dirty = true;
                }
                dirty |= ui.checkbox(&mut h.link.share_arming, "Arming or disarming Away mode here does the same on my linked devices").changed();
                dirty |= ui.checkbox(&mut h.link.share_plan, "Share my house plan and Wi-Fi measurements with linked devices, and take theirs (the newest edit wins)").changed();
                if let Some(u) = &self.sync_undo {
                    if ui.button("Undo the last plan sync").clicked() {
                        h.floors = u.clone();
                        h.plan_rev = now_ms();
                        self.sync_undo = None;
                        self.sync_note = "The last plan sync was undone.".into();
                        self.sync_key = None;
                        dirty = true;
                        undone = true;
                    }
                }
                if ui.button("Forget this pairing").clicked() {
                    h.link.key_hex.clear();
                    self.rekey_confirm = false;
                    dirty = true;
                }
                ui.separator();
                ui.label(RichText::new("If a linked device is lost or stolen, or someone else saw your code").strong());
                if !self.rekey_confirm {
                    if ui.button("Replace the pairing code...").clicked() {
                        self.rekey_confirm = true;
                    }
                } else {
                    ui.label("This cuts off every linked device, including the lost one, because they all use the old code. Afterwards type the new code on each device you still have.");
                    ui.horizontal(|ui| {
                        if ui.button("Yes, replace it").clicked() {
                            h.link.key_hex = link::Key::generate().to_hex();
                            self.linkrt.reset_peers();
                            self.rekey_confirm = false;
                            self.sync_note = "New pairing code made. Devices with the old code can no longer read or send anything. Type the new code on each device you still have.".into();
                            dirty = true;
                        }
                        if ui.button("Cancel").clicked() {
                            self.rekey_confirm = false;
                        }
                    });
                }
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.link_code_input).hint_text("new code from another device").desired_width(300.0));
                    if ui.button("Switch to this code").clicked() {
                        match link::Key::from_code(&self.link_code_input) {
                            Some(k) => {
                                h.link.key_hex = k.to_hex();
                                self.link_code_input.clear();
                                self.linkrt.reset_peers();
                                self.sync_note = "Switched to the new pairing code.".into();
                                dirty = true;
                            }
                            None => self.status = "That code is not right. Check it for typing mistakes.".into(),
                        }
                    }
                });
            }
        }
        if let Some(e) = &self.linkrt.error {
            ui.colored_label(Color32::from_rgb(160, 60, 40), e.as_str());
        }
        for b in &self.linkrt.bad_peers {
            ui.colored_label(Color32::from_rgb(160, 60, 40), b.as_str());
        }
        if self.linkrt.running() {
            ui.label(format!("Linked and listening on port {}. Devices heard from:", self.linkrt.running_port()));
            if self.linkrt.peers.is_empty() {
                ui.label("-- none yet");
            }
            for p in self.linkrt.peers.values() {
                let (name, mv, cov) = p.status.as_ref().map_or(("?".to_string(), String::new(), String::new()), |s| (s.name.clone(), if s.wifi == 2 || s.sound == 2 { format!(" | movement {}", s.place) } else { " | quiet".to_string() }, s.covered_pct.map_or(String::new(), |c| format!(" | watches about {c:.0}% of its floor"))));
                ui.label(format!("{name} ({}) heard {} s ago{mv}{cov}", p.from.ip(), p.last.elapsed().as_secs()));
            }
        }
        if !self.sync_note.is_empty() {
            ui.label(RichText::new(self.sync_note.as_str()).small());
        }
        if dirty {
            self.save();
        }
        if undone {
            self.refresh_derived();
        }
    }
}

struct TeamPeer {
    name: String,
    x: f32,
    y: f32,
    ring: Option<f32>,
}
