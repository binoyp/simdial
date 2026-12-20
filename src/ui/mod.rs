//! The window: one entity holding all UI state, with each screen in its own file.

mod call;
mod console;
mod dialer;
mod recents;
mod settings;
pub mod theme;
mod widgets;

use crate::audio::{self, AudioDevices};
use crate::config::Config;
use crate::history::History;
use crate::modem::{
    self, ports, CallInfo, CallState, Command, ConnState, DeviceKind, DeviceSettings, DeviceStatus, Event, LogEntry, ModemHandle,
};
use futures::StreamExt;
use gpui::{div, prelude::*, px, App, Context, FocusHandle, FontWeight, KeyDownEvent, ScrollHandle, SharedString, Window};
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use theme::*;
use widgets::{icon, signal_bars};

const MAX_LOG_LINES: usize = 600;
const NOTICE_LIFETIME: Duration = Duration::from_secs(8);
const SIDEBAR_WIDTH: f32 = 264.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Keypad,
    Recents,
    Settings,
    Console,
}

impl View {
    const ALL: [View; 4] = [View::Keypad, View::Recents, View::Settings, View::Console];

    fn label(self) -> &'static str {
        match self {
            View::Keypad => "Keypad",
            View::Recents => "Recents",
            View::Settings => "Advanced",
            View::Console => "Console",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            View::Keypad => "keypad",
            View::Recents => "clock",
            View::Settings => "sliders",
            View::Console => "terminal",
        }
    }

    pub fn parse(name: &str) -> Option<View> {
        match name.to_lowercase().as_str() {
            "keypad" => Some(View::Keypad),
            "recents" => Some(View::Recents),
            "settings" | "advanced" => Some(View::Settings),
            "console" => Some(View::Console),
            _ => None,
        }
    }
}

struct Device {
    kind: DeviceKind,
    handle: ModemHandle,
    status: DeviceStatus,
    call: Option<CallInfo>,
    log: VecDeque<LogEntry>,
}

struct Notice {
    id: u64,
    device: DeviceKind,
    text: String,
    at: Instant,
}

/// Options decided on the command line.
#[derive(Clone, Debug)]
pub struct Launch {
    pub demo: bool,
    pub view: View,
    pub device: DeviceKind,
    pub ui_font: SharedString,
    pub mono_font: SharedString,
}

pub struct PhoneApp {
    focus: FocusHandle,
    demo: bool,
    ui_font: SharedString,
    mono_font: SharedString,

    config: Config,
    history: History,
    devices: [Device; 2],
    selected: DeviceKind,
    view: View,

    /// The number being typed on the keypad.
    dial: String,
    /// Tones sent during the current call.
    dtmf: String,
    show_dtmf: bool,

    console_input: String,
    console_last: String,
    console_scroll: ScrollHandle,

    /// Which dropdown is open, by id.
    open_select: Option<&'static str>,
    serial_ports: Vec<ports::PortChoice>,
    audio_devices: AudioDevices,

    notices: Vec<Notice>,
    next_notice_id: u64,
}

impl PhoneApp {
    pub fn new(launch: Launch, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = if launch.demo { Config::default() } else { Config::load() };
        let (events, mut incoming) = futures::channel::mpsc::unbounded();

        let devices = DeviceKind::ALL.map(|kind| {
            let settings = match kind {
                DeviceKind::Sim7600 => DeviceSettings::Sim7600(config.sim7600.clone()),
                DeviceKind::A6 => DeviceSettings::A6(config.a6.clone()),
            };
            Device {
                kind,
                handle: modem::spawn(kind, settings, launch.demo, events.clone()),
                status: DeviceStatus::default(),
                call: None,
                log: VecDeque::new(),
            }
        });

        // Modem events arrive from worker threads; apply them on the UI thread.
        cx.spawn(async move |this, cx| {
            while let Some((kind, event)) = incoming.next().await {
                let mut batch = vec![(kind, event)];
                while let Ok(more) = incoming.try_recv() {
                    batch.push(more);
                }
                let alive = this.update(cx, |this, cx| {
                    for (kind, event) in batch {
                        this.on_event(kind, event, cx);
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        // Keeps call timers, level meters and expiring notices moving.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            let alive = this.update(cx, |this, cx| {
                let before = this.notices.len();
                this.notices.retain(|n| n.at.elapsed() < NOTICE_LIFETIME);
                if this.any_call().is_some() || this.notices.len() != before {
                    cx.notify();
                }
            });
            if alive.is_err() {
                break;
            }
        })
        .detach();

        let focus = cx.focus_handle();
        focus.focus(window, cx);

        Self {
            focus,
            demo: launch.demo,
            ui_font: launch.ui_font,
            mono_font: launch.mono_font,
            history: History::load(!launch.demo),
            config,
            devices,
            selected: launch.device,
            view: launch.view,
            dial: String::new(),
            dtmf: String::new(),
            show_dtmf: false,
            console_input: String::new(),
            console_last: String::new(),
            console_scroll: ScrollHandle::new(),
            open_select: None,
            serial_ports: ports::list(),
            audio_devices: audio::list_devices(),
            notices: Vec::new(),
            next_notice_id: 0,
        }
    }

    // ----- state helpers -----

    fn device(&self, kind: DeviceKind) -> &Device {
        &self.devices[kind.index()]
    }

    fn device_mut(&mut self, kind: DeviceKind) -> &mut Device {
        &mut self.devices[kind.index()]
    }

    fn current(&self) -> &Device {
        self.device(self.selected)
    }

    /// The device with a call in progress, preferring the selected one.
    fn any_call(&self) -> Option<DeviceKind> {
        if self.current().call.is_some() {
            return Some(self.selected);
        }
        self.devices.iter().find(|d| d.call.is_some()).map(|d| d.kind)
    }

    fn send(&self, kind: DeviceKind, command: Command) {
        self.device(kind).handle.send(command);
    }

    fn notify_user(&mut self, device: DeviceKind, text: impl Into<String>) {
        let text = text.into();
        // The same problem repeated should refresh the message, not stack up.
        self.notices.retain(|n| n.text != text);
        self.next_notice_id += 1;
        self.notices.push(Notice { id: self.next_notice_id, device, text, at: Instant::now() });
        if self.notices.len() > 3 {
            self.notices.remove(0);
        }
    }

    fn on_event(&mut self, kind: DeviceKind, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Status(status) => self.device_mut(kind).status = status,
            Event::Call(call) => {
                let had_call = self.device(kind).call.is_some();
                let is_new_incoming = !had_call && call.as_ref().is_some_and(|c| c.state == CallState::Incoming);
                if call.is_none() {
                    self.dtmf.clear();
                    self.show_dtmf = false;
                }
                self.device_mut(kind).call = call;
                if is_new_incoming {
                    // Bring the ringing device to the front.
                    self.selected = kind;
                    self.open_select = None;
                    cx.activate(true);
                }
            }
            Event::Ended(record) => self.history.push(record),
            Event::Log(entry) => {
                let log = &mut self.device_mut(kind).log;
                log.push_back(entry);
                while log.len() > MAX_LOG_LINES {
                    log.pop_front();
                }
                if kind == self.selected && self.view == View::Console {
                    self.console_scroll.scroll_to_bottom();
                }
            }
            Event::Notice(text) => self.notify_user(kind, text),
        }
    }

    fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.view = view;
        self.open_select = None;
        match view {
            View::Settings => self.refresh_hardware_lists(),
            View::Console => self.console_scroll.scroll_to_bottom(),
            _ => {}
        }
        cx.notify();
    }

    fn select_device(&mut self, kind: DeviceKind, cx: &mut Context<Self>) {
        self.selected = kind;
        self.open_select = None;
        if self.view == View::Console {
            self.console_scroll.scroll_to_bottom();
        }
        cx.notify();
    }

    fn refresh_hardware_lists(&mut self) {
        self.serial_ports = ports::list();
        self.audio_devices = audio::list_devices();
    }

    // ----- call actions -----

    fn place_call(&mut self, cx: &mut Context<Self>) {
        let number = self.dial.trim().to_string();
        if number.is_empty() {
            // Like a real phone: the call button recalls the last number dialled.
            if let Some(last) = self.history.entries.first() {
                self.dial = last.number.clone();
                cx.notify();
            }
            return;
        }
        let status = &self.current().status;
        if !status.can_call() {
            let reason = self.cannot_call_reason().unwrap_or_else(|| "This device cannot place calls right now.".into());
            self.notify_user(self.selected, reason);
            cx.notify();
            return;
        }
        self.send(self.selected, Command::Dial(number));
        self.dial.clear();
        cx.notify();
    }

    /// Why the selected device cannot call, in words for the user. None if it can.
    fn cannot_call_reason(&self) -> Option<String> {
        let status = &self.current().status;
        if status.can_call() {
            return None;
        }
        Some(match status.conn {
            ConnState::Disabled => "This device is turned off in Advanced.".to_string(),
            ConnState::Searching => "Board not connected.".to_string(),
            ConnState::Error => "Connection problem. Open Advanced for details.".to_string(),
            ConnState::Ready => status.summary(),
        })
    }

    fn hang_up(&mut self, kind: DeviceKind, cx: &mut Context<Self>) {
        self.send(kind, Command::Hangup);
        cx.notify();
    }

    fn answer(&mut self, kind: DeviceKind, cx: &mut Context<Self>) {
        self.send(kind, Command::Answer);
        cx.notify();
    }

    fn toggle_mute(&mut self, kind: DeviceKind, cx: &mut Context<Self>) {
        if let Some(call) = &self.device(kind).call {
            self.send(kind, Command::SetMute(!call.muted));
        }
        cx.notify();
    }

    fn send_dtmf(&mut self, kind: DeviceKind, key: char, cx: &mut Context<Self>) {
        self.dtmf.push(key);
        self.send(kind, Command::Dtmf(key));
        cx.notify();
    }

    // ----- keyboard -----

    fn on_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let key = keystroke.key.as_str();
        let modifiers = &keystroke.modifiers;

        if modifiers.control || modifiers.platform {
            match key {
                "v" => self.paste(cx),
                "1" => self.set_view(View::Keypad, cx),
                "2" => self.set_view(View::Recents, cx),
                "3" => self.set_view(View::Settings, cx),
                "4" => self.set_view(View::Console, cx),
                _ => {}
            }
            return;
        }
        if modifiers.alt {
            return;
        }
        if self.open_select.is_some() {
            if key == "escape" {
                self.open_select = None;
                cx.notify();
            }
            return;
        }

        // A call in progress takes the keyboard, except while typing in the console.
        if let Some(kind) = self.any_call().filter(|_| self.view != View::Console) {
            let state = self.device(kind).call.as_ref().map(|c| c.state);
            match key {
                "enter" if state == Some(CallState::Incoming) => self.answer(kind, cx),
                "escape" => self.hang_up(kind, cx),
                "m" if state == Some(CallState::Active) => self.toggle_mute(kind, cx),
                _ => {
                    if state == Some(CallState::Active) {
                        if let Some(c) = typed_char(keystroke).filter(|c| c.is_ascii_digit() || matches!(c, '*' | '#')) {
                            self.show_dtmf = true;
                            self.send_dtmf(kind, c, cx);
                        }
                    }
                }
            }
            return;
        }

        match self.view {
            View::Keypad | View::Recents => match key {
                "enter" => self.place_call(cx),
                "backspace" => {
                    self.dial.pop();
                    cx.notify();
                }
                "escape" | "delete" => {
                    self.dial.clear();
                    cx.notify();
                }
                _ => {
                    if let Some(c) = typed_char(keystroke).filter(|c| is_dialable(*c)) {
                        self.view = View::Keypad;
                        self.push_digit(c, cx);
                    }
                }
            },
            View::Console => match key {
                "enter" => self.submit_console(cx),
                "backspace" => {
                    self.console_input.pop();
                    cx.notify();
                }
                "escape" => {
                    self.console_input.clear();
                    cx.notify();
                }
                "up" => {
                    self.console_input = self.console_last.clone();
                    cx.notify();
                }
                _ => {
                    if let Some(text) = keystroke.key_char.as_ref().filter(|t| t.chars().all(|c| !c.is_control())) {
                        self.console_input.push_str(text);
                        cx.notify();
                    }
                }
            },
            View::Settings => {}
        }
    }

    fn push_digit(&mut self, c: char, cx: &mut Context<Self>) {
        // A plus sign only makes sense at the start.
        if c == '+' && !self.dial.is_empty() {
            return;
        }
        if self.dial.len() < 32 {
            self.dial.push(c);
        }
        cx.notify();
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else { return };
        match self.view {
            View::Console => self.console_input.push_str(text.lines().next().unwrap_or("").trim()),
            View::Keypad | View::Recents => {
                // Accept numbers copied with spaces, dashes or brackets.
                let cleaned: String = text.chars().filter(|c| is_dialable(*c)).take(32).collect();
                if !cleaned.is_empty() {
                    self.dial = cleaned;
                    self.view = View::Keypad;
                }
            }
            View::Settings => {}
        }
        cx.notify();
    }

    // ----- rendering -----

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(SIDEBAR_WIDTH))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(hex(SIDEBAR))
            .border_r_1()
            .border_color(hex(BORDER))
            .child(
                div()
                    .px(px(20.))
                    .pt(px(20.))
                    .pb(px(14.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(div().size(px(30.)).rounded(px(9.)).bg(hex(GREEN)).flex().items_center().justify_center().child(icon(
                        "phone",
                        16.,
                        hex(0xffffff),
                    )))
                    .child(div().text_size(px(17.)).font_weight(FontWeight::BOLD).child("SimDial"))
                    .when(self.demo, |el| {
                        el.child(
                            div()
                                .ml_auto()
                                .px(px(8.))
                                .py(px(2.))
                                .rounded(px(6.))
                                .bg(hexa(AMBER_SOFT))
                                .text_color(hex(AMBER))
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("DEMO"),
                        )
                    }),
            )
            .child(section_label("Devices"))
            .child(
                div()
                    .px(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .children(DeviceKind::ALL.map(|kind| self.render_device_card(kind, cx))),
            )
            .child(div().h(px(10.)))
            .child(section_label("Phone"))
            .child(div().px(px(12.)).flex().flex_col().gap(px(2.)).children(View::ALL.iter().enumerate().map(|(i, &view)| {
                let active = self.view == view;
                div()
                    .id(("nav", i))
                    .h(px(38.))
                    .px(px(12.))
                    .rounded(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .cursor_pointer()
                    .text_color(hex(if active { TEXT } else { TEXT_MUTED }))
                    .when(active, |el| el.bg(hex(PANEL_ACTIVE)))
                    .when(!active, |el| el.hover(|s| s.bg(hex(PANEL_HOVER)).text_color(hex(TEXT))))
                    .on_click(cx.listener(move |this, _, _, cx| this.set_view(view, cx)))
                    .child(icon(view.icon(), 17., hex(if active { ACCENT } else { TEXT_MUTED })))
                    .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(view.label()))
                    .child(div().ml_auto().text_size(px(11.)).text_color(hex(TEXT_FAINT)).child(format!("Ctrl {}", i + 1)))
            })))
            .child(div().flex_1())
            .child(
                div()
                    .px(px(20.))
                    .pb(px(16.))
                    .text_size(px(11.))
                    .line_height(px(16.))
                    .text_color(hex(TEXT_FAINT))
                    .child(format!("SimDial {}", env!("CARGO_PKG_VERSION"))),
            )
    }

    fn render_device_card(&self, kind: DeviceKind, cx: &mut Context<Self>) -> impl IntoElement {
        let device = self.device(kind);
        let status = &device.status;
        let selected = self.selected == kind;
        let (dot, line) = match &device.call {
            Some(call) => (GREEN, call::state_text(call)),
            None => (
                match status.conn {
                    ConnState::Ready if status.registration.is_registered() => GREEN,
                    ConnState::Ready | ConnState::Error => AMBER,
                    _ => TEXT_FAINT,
                },
                status.summary(),
            ),
        };

        div()
            .id(("device", kind.index()))
            .relative()
            .p(px(12.))
            .rounded(px(12.))
            .border_1()
            .cursor_pointer()
            .flex()
            .flex_col()
            .gap(px(6.))
            .map(|el| {
                if selected {
                    el.bg(hex(PANEL_ACTIVE)).border_color(hex(ACCENT))
                } else {
                    el.bg(hex(PANEL)).border_color(hex(BORDER)).hover(|s| s.bg(hex(PANEL_HOVER)))
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| this.select_device(kind, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(kind.name()))
                            .child(div().text_size(px(11.)).text_color(hex(TEXT_FAINT)).child(kind.maker())),
                    )
                    .child(signal_bars(if status.conn == ConnState::Ready { status.bars() } else { 0 }, 16.)),
            )
            .child(
                div().flex().items_center().gap(px(7.)).child(div().size(px(7.)).flex_none().rounded_full().bg(hex(dot))).child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(12.))
                        .text_color(hex(if selected { TEXT } else { TEXT_MUTED }))
                        .child(line),
                ),
            )
    }

    fn render_notices(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div().absolute().bottom(px(18.)).right(px(18.)).w(px(380.)).flex().flex_col().gap(px(8.)).children(
            self.notices.iter().map(|notice| {
                let id = notice.id;
                div()
                    .id(("notice", id as usize))
                    .occlude()
                    .p(px(12.))
                    .rounded(px(12.))
                    .bg(hex(PANEL_ACTIVE))
                    .border_1()
                    .border_color(hex(BORDER_STRONG))
                    .shadow_lg()
                    .flex()
                    .gap(px(10.))
                    .child(div().pt(px(1.)).child(icon("alert", 16., hex(AMBER))))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(hex(TEXT_FAINT))
                                    .child(notice.device.name()),
                            )
                            .child(div().text_size(px(13.)).line_height(px(18.)).child(notice.text.clone())),
                    )
                    .child(
                        div()
                            .id(("notice-close", id as usize))
                            .size(px(22.))
                            .flex_none()
                            .rounded(px(6.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(hex(PANEL_HOVER)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.notices.retain(|n| n.id != id);
                                cx.notify();
                            }))
                            .child(icon("x", 13., hex(TEXT_MUTED))),
                    )
            }),
        )
    }
}

fn section_label(text: &'static str) -> impl IntoElement {
    div()
        .px(px(20.))
        .pt(px(8.))
        .pb(px(8.))
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(hex(TEXT_FAINT))
        .child(text.to_uppercase())
}

fn is_dialable(c: char) -> bool {
    c.is_ascii_digit() || matches!(c, '+' | '*' | '#')
}

/// The single character a key press produces, if any.
fn typed_char(keystroke: &gpui::Keystroke) -> Option<char> {
    let text = keystroke.key_char.as_ref()?;
    let mut chars = text.chars();
    let first = chars.next()?;
    chars.next().is_none().then_some(first)
}

impl Render for PhoneApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let call_device = self.any_call();
        let main = match call_device {
            // A call takes over the main area, except in the console where the log matters.
            Some(kind) if self.view != View::Console => self.render_call(kind, cx).into_any_element(),
            _ => match self.view {
                View::Keypad => self.render_dialer(cx).into_any_element(),
                View::Recents => self.render_recents(cx).into_any_element(),
                View::Settings => self.render_settings(cx).into_any_element(),
                View::Console => self.render_console(cx).into_any_element(),
            },
        };

        div()
            .id("root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .relative()
            .size_full()
            .flex()
            .bg(hex(BG))
            .text_color(hex(TEXT))
            .font_family(self.ui_font.clone())
            .text_size(px(14.))
            .child(self.render_sidebar(cx))
            .child(div().flex_1().min_w(px(0.)).h_full().flex().flex_col().child(main))
            .when(self.open_select.is_some(), |el| {
                // While a dropdown is open, a click anywhere else only closes it.
                el.child(div().id("select-backdrop").absolute().inset_0().occlude().on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.open_select = None;
                        cx.notify();
                    }),
                ))
            })
            .child(self.render_notices(cx))
    }
}

pub fn open(launch: Launch, cx: &mut App) {
    use gpui::{size, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
    let bounds = Bounds::centered(None, size(px(1000.), px(720.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions { title: Some("SimDial".into()), ..Default::default() }),
        window_min_size: Some(size(px(820.), px(600.))),
        app_id: Some("simdial".into()),
        ..Default::default()
    };
    cx.open_window(options, |window, cx| cx.new(|cx| PhoneApp::new(launch, window, cx))).detach_and_log_err(cx);
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
    cx.activate(true);
}
