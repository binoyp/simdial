//! Advanced configuration for the selected board. Every change is saved and
//! pushed to the modem immediately.

use super::theme::*;
use super::widgets::{button, card, icon, info_row, setting_row, toggle, ButtonKind};
use super::PhoneApp;
use crate::config::{self, A6Settings, AudioRoute, Config, SampleRate, Sim7600Settings, A6_BAUD_RATES, AUTO};
use crate::modem::{Command, ConnState, DeviceKind, DeviceSettings, DeviceStatus, Registration, SimState};
use gpui::{anchored, deferred, div, prelude::*, px, AnyElement, Context, FontWeight};

const SELECT_WIDTH: f32 = 310.0;

/// One entry in a dropdown: the stored value, its label and a secondary line.
struct Choice {
    value: String,
    label: String,
    detail: String,
}

impl Choice {
    fn new(value: impl Into<String>, label: impl Into<String>, detail: impl Into<String>) -> Self {
        Self { value: value.into(), label: label.into(), detail: detail.into() }
    }
}

fn signal_text(status: &DeviceStatus) -> String {
    match status.signal {
        // AT+CSQ maps linearly onto dBm: 0 is -113 dBm, 31 is -51 dBm.
        Some(v) => format!("{} of 31  ({} dBm)", v, -113 + 2 * v as i32),
        None => "Unknown".into(),
    }
}

fn sim_text(sim: SimState) -> &'static str {
    match sim {
        SimState::Ready => "Ready",
        SimState::Missing => "Not inserted",
        SimState::Locked => "Locked (PIN required)",
        SimState::Unknown => "Unknown",
    }
}

fn registration_text(registration: Registration) -> &'static str {
    match registration {
        Registration::Home => "Registered, home network",
        Registration::Roaming => "Registered, roaming",
        Registration::Searching => "Searching",
        Registration::Denied => "Denied by the network",
        Registration::NotRegistered => "Not registered",
        Registration::Unknown => "Unknown",
    }
}

fn or_dash(text: &str) -> String {
    if text.is_empty() {
        "—".into()
    } else {
        text.to_string()
    }
}

impl PhoneApp {
    /// Changes the configuration, saves it and tells the affected modem.
    pub(super) fn update_config(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Config)) {
        let before = self.config.clone();
        change(&mut self.config);
        if self.config.sim7600 != before.sim7600 {
            self.send(DeviceKind::Sim7600, Command::Apply(DeviceSettings::Sim7600(self.config.sim7600.clone())));
        }
        if self.config.a6 != before.a6 {
            self.send(DeviceKind::A6, Command::Apply(DeviceSettings::A6(self.config.a6.clone())));
        }
        if !self.demo && self.config != before {
            if let Err(error) = self.config.save() {
                self.notify_user(self.selected, format!("Could not save settings: {error}"));
            }
        }
        cx.notify();
    }

    fn port_choices(&self, auto_detail: &str) -> Vec<Choice> {
        let mut choices = vec![Choice::new(AUTO, "Detect automatically", auto_detail)];
        choices.extend(self.serial_ports.iter().map(|p| Choice::new(p.path.clone(), p.path.clone(), p.label.clone())));
        choices
    }

    fn audio_choices(&self, outputs: bool) -> Vec<Choice> {
        let devices = if outputs { &self.audio_devices.outputs } else { &self.audio_devices.inputs };
        let mut choices = vec![Choice::new("", "System default", "Follows your desktop's sound settings")];
        choices.extend(devices.iter().map(|d| Choice::new(d.name.clone(), d.description.clone(), "")));
        choices
    }

    /// A dropdown. `on_pick` receives the chosen value and edits the configuration.
    fn select(
        &self,
        id: &'static str,
        current: &str,
        choices: Vec<Choice>,
        cx: &mut Context<Self>,
        on_pick: impl Fn(&mut Config, String) + Clone + 'static,
    ) -> impl IntoElement {
        let open = self.open_select == Some(id);
        // A stored value that is no longer present (an unplugged port) is still shown as itself.
        let current_label =
            choices.iter().find(|c| c.value == current).map(|c| c.label.clone()).unwrap_or_else(|| current.to_string());

        div()
            .relative()
            .w(px(SELECT_WIDTH))
            .child(
                div()
                    .id(id)
                    .h(px(34.))
                    .px(px(12.))
                    .rounded(px(8.))
                    .bg(hex(BG))
                    .border_1()
                    .border_color(hex(if open { ACCENT } else { BORDER_STRONG }))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .hover(|s| s.border_color(hex(TEXT_FAINT)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.refresh_hardware_lists();
                        this.open_select = Some(id);
                        cx.notify();
                    }))
                    .child(div().flex_1().min_w(px(0.)).truncate().text_size(px(13.)).child(current_label))
                    .child(icon("chevron-down", 14., hex(TEXT_MUTED))),
            )
            .when(open, |el| {
                let current = current.to_string();
                el.child(
                    div().absolute().top(px(38.)).left_0().child(
                        deferred(
                            anchored().snap_to_window_with_margin(px(8.)).child(
                                div()
                                    .id((id, 1usize))
                                    .occlude()
                                    .w(px(SELECT_WIDTH + 50.))
                                    .max_h(px(300.))
                                    .overflow_y_scroll()
                                    .py(px(5.))
                                    .rounded(px(10.))
                                    .bg(hex(PANEL_ACTIVE))
                                    .border_1()
                                    .border_color(hex(BORDER_STRONG))
                                    .shadow_lg()
                                    .children(choices.into_iter().enumerate().map(|(i, choice)| {
                                        let on_pick = on_pick.clone();
                                        let selected = choice.value == current;
                                        let value = choice.value.clone();
                                        div()
                                            .id((id, i + 2))
                                            .mx(px(5.))
                                            .px(px(10.))
                                            .py(px(7.))
                                            .rounded(px(7.))
                                            .flex()
                                            .items_center()
                                            .gap(px(10.))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(hex(BORDER_STRONG)))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let value = value.clone();
                                                let on_pick = on_pick.clone();
                                                this.open_select = None;
                                                this.update_config(cx, move |config| on_pick(config, value));
                                            }))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w(px(0.))
                                                    .child(div().truncate().text_size(px(13.)).child(choice.label))
                                                    .when(!choice.detail.is_empty(), |el| {
                                                        el.child(
                                                            div()
                                                                .truncate()
                                                                .text_size(px(11.))
                                                                .text_color(hex(TEXT_MUTED))
                                                                .child(choice.detail),
                                                        )
                                                    }),
                                            )
                                            .when(selected, |el| el.child(icon("check", 14., hex(ACCENT))))
                                    })),
                            ),
                        )
                        .with_priority(1),
                    ),
                )
            })
    }

    /// A row of cells for picking one of a small set of ordered values.
    fn level_picker(
        &self,
        id: &'static str,
        values: Vec<i32>,
        current: i32,
        label: String,
        cx: &mut Context<Self>,
        on_pick: impl Fn(&mut Config, i32) + Clone + 'static,
    ) -> impl IntoElement {
        let cell_width = if values.len() > 12 { 9. } else { 16. };
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().w(px(64.)).text_size(px(13.)).text_color(hex(TEXT_MUTED)).flex().justify_end().child(label))
            .child(div().flex().items_center().gap(px(3.)).children(values.into_iter().enumerate().map(|(i, value)| {
                let on_pick = on_pick.clone();
                let lit = value <= current;
                div()
                    .id((id, i))
                    .w(px(cell_width))
                    .h(px(24.))
                    .rounded(px(3.))
                    .cursor_pointer()
                    .bg(hex(if lit { ACCENT } else { BORDER_STRONG }))
                    .hover(|s| s.bg(hex(if lit { 0x7aa2ff } else { TEXT_FAINT })))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let on_pick = on_pick.clone();
                        this.update_config(cx, move |config| on_pick(config, value));
                    }))
            })))
    }

    /// A small group of mutually exclusive buttons.
    fn segmented<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        options: &[(T, &'static str)],
        current: T,
        cx: &mut Context<Self>,
        on_pick: impl Fn(&mut Config, T) + Clone + 'static,
    ) -> impl IntoElement {
        div().p(px(3.)).rounded(px(9.)).bg(hex(BG)).border_1().border_color(hex(BORDER_STRONG)).flex().gap(px(2.)).children(
            options.iter().enumerate().map(|(i, &(value, label))| {
                let on_pick = on_pick.clone();
                let active = value == current;
                div()
                    .id((id, i))
                    .h(px(26.))
                    .px(px(12.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .text_size(px(13.))
                    .map(|el| {
                        if active {
                            el.bg(hex(ACCENT)).text_color(hex(0xffffff)).font_weight(FontWeight::MEDIUM)
                        } else {
                            el.text_color(hex(TEXT_MUTED)).hover(|s| s.bg(hex(PANEL_HOVER)).text_color(hex(TEXT)))
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let on_pick = on_pick.clone();
                        this.update_config(cx, move |config| on_pick(config, value));
                    }))
                    .child(label)
            }),
        )
    }

    fn enabled_toggle(&self, kind: DeviceKind, enabled: bool, cx: &mut Context<Self>) -> impl IntoElement {
        toggle(("enabled", kind.index()), enabled).on_click(cx.listener(move |this, _, _, cx| {
            this.update_config(cx, move |config| match kind {
                DeviceKind::Sim7600 => config.sim7600.enabled = !enabled,
                DeviceKind::A6 => config.a6.enabled = !enabled,
            });
        }))
    }

    /// The banner at the top of the page: state, port and a reconnect button.
    fn connection_banner(&self, kind: DeviceKind, cx: &mut Context<Self>) -> impl IntoElement {
        let status = &self.device(kind).status;
        let (color, soft, title) = match status.conn {
            ConnState::Ready => (GREEN, GREEN_SOFT, "Connected"),
            ConnState::Error => (AMBER, AMBER_SOFT, "Connection problem"),
            ConnState::Searching => (TEXT_MUTED, 0xffffff0d, "Looking for the board"),
            ConnState::Disabled => (TEXT_MUTED, 0xffffff0d, "Turned off"),
        };
        let detail = match status.conn {
            ConnState::Ready => format!("{} on {}", status.summary(), status.port),
            ConnState::Disabled => "Switch it on below to use this board.".to_string(),
            _ => status.detail.clone(),
        };
        div()
            .p(px(16.))
            .rounded(px(14.))
            .bg(hexa(soft))
            .border_1()
            .border_color(hex(color).opacity(0.35))
            .flex()
            .items_center()
            .gap(px(14.))
            .child(div().size(px(10.)).flex_none().rounded_full().bg(hex(color)))
            .child(
                div().flex_1().min_w(px(0.)).child(div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(title)).when(
                    !detail.is_empty(),
                    |el| {
                        el.child(
                            div().pt(px(2.)).text_size(px(12.)).line_height(px(17.)).text_color(hex(TEXT_MUTED)).child(detail),
                        )
                    },
                ),
            )
            .when(status.conn != ConnState::Disabled, |el| {
                el.child(button(("reconnect", kind.index()), "Reconnect", Some("refresh"), ButtonKind::Neutral).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.refresh_hardware_lists();
                        this.send(kind, Command::Reconnect);
                        cx.notify();
                    }),
                ))
            })
    }

    fn sim7600_cards(&self, s: &Sim7600Settings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let status = &self.device(DeviceKind::Sim7600).status;
        let rate = match status.audio_rate {
            Some(hz) => format!("{} kHz", hz / 1000),
            None => "—".into(),
        };
        vec![
            card("Connection", Some("The modem exposes several serial ports over USB. SimDial needs one AT port that no other program is using, and the audio port."))
                .child(setting_row("Use this board", "", self.enabled_toggle(DeviceKind::Sim7600, s.enabled, cx)))
                .child(setting_row(
                    "AT command port",
                    "For dialling and status",
                    self.select("sim-at-port", &s.at_port, self.port_choices("/dev/sim7600-at, or USB interface 3"), cx, |c, v| c.sim7600.at_port = v),
                ))
                .child(setting_row(
                    "Audio port",
                    "Carries the call's sound",
                    self.select("sim-audio-port", &s.audio_port, self.port_choices("/dev/sim7600-audio, or USB interface 4"), cx, |c, v| c.sim7600.audio_port = v),
                ))
                .into_any_element(),
            card("Call audio", Some("The call's sound travels over USB and is played through this computer."))
                .child(setting_row(
                    "Speaker",
                    "Where you hear the caller",
                    self.select("sim-output", &s.output_device, self.audio_choices(true), cx, |c, v| c.sim7600.output_device = v),
                ))
                .child(setting_row(
                    "Microphone",
                    "What the caller hears",
                    self.select("sim-input", &s.input_device, self.audio_choices(false), cx, |c, v| c.sim7600.input_device = v),
                ))
                .child(setting_row(
                    "Caller volume boost",
                    "Applied on this computer",
                    self.level_picker("sim-rx-gain", (-3..=12).map(|i| i * 2).collect(), s.rx_gain_db, format!("{:+} dB", s.rx_gain_db), cx, |c, v| {
                        c.sim7600.rx_gain_db = v
                    }),
                ))
                .child(setting_row(
                    "Microphone boost",
                    "Lower it if you sound distorted",
                    self.level_picker("sim-tx-gain", (-6..=6).map(|i| i * 2).collect(), s.tx_gain_db, format!("{:+} dB", s.tx_gain_db), cx, |c, v| {
                        c.sim7600.tx_gain_db = v
                    }),
                ))
                .child(setting_row(
                    "Sample rate",
                    "Takes effect on the next call",
                    self.segmented(
                        "sim-rate",
                        &[(SampleRate::Auto, "Keep modem's"), (SampleRate::Narrow, "8 kHz"), (SampleRate::Wide, "16 kHz")],
                        s.sample_rate,
                        cx,
                        |c, v| c.sim7600.sample_rate = v,
                    ),
                ))
                .into_any_element(),
            card("Modem levels", Some("Gain stages inside the modem, before the audio reaches this computer."))
                .child(setting_row(
                    "Speaker volume",
                    "AT+CLVL",
                    self.level_picker("sim-clvl", (0..=5).collect(), s.speaker_volume as i32, format!("{} of 5", s.speaker_volume), cx, |c, v| {
                        c.sim7600.speaker_volume = v as u8
                    }),
                ))
                .child(setting_row(
                    "Microphone gain",
                    "AT+CMICGAIN",
                    self.level_picker("sim-mic", (0..=8).collect(), s.mic_gain as i32, format!("{} of 8", s.mic_gain), cx, |c, v| {
                        c.sim7600.mic_gain = v as u8
                    }),
                ))
                .into_any_element(),
            self.about_card(status).child(info_row("USB audio format", rate)).into_any_element(),
        ]
    }

    fn a6_cards(&self, s: &A6Settings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let status = &self.device(DeviceKind::A6).status;
        let baud_choices = A6_BAUD_RATES
            .iter()
            .map(|b| Choice::new(b.to_string(), format!("{b} baud"), if *b == 115_200 { "Factory default" } else { "" }))
            .collect();
        vec![
            card("Connection", Some("The A6 talks over a plain UART, so it reaches this computer through a USB-UART bridge wired to its U_TXD and U_RXD pins."))
                .child(setting_row("Use this board", "", self.enabled_toggle(DeviceKind::A6, s.enabled, cx)))
                .child(setting_row(
                    "Serial port",
                    "The bridge the module is wired to",
                    self.select("a6-port", &s.port, self.port_choices("Looks for a known USB-UART bridge"), cx, |c, v| c.a6.port = v),
                ))
                .child(setting_row(
                    "Baud rate",
                    "Must match the module",
                    self.select("a6-baud", &s.baud.to_string(), baud_choices, cx, |c, v| {
                        c.a6.baud = v.parse().unwrap_or(115_200)
                    }),
                ))
                .into_any_element(),
            card("Call audio", Some("The module handles sound itself. Plug a headset into its jack, or wire a microphone and speaker to its audio pins."))
                .child(setting_row(
                    "Output",
                    "AT+SNFS",
                    self.segmented(
                        "a6-route",
                        &[(AudioRoute::Earphone, "Earphone"), (AudioRoute::Loudspeaker, "Loudspeaker")],
                        s.route,
                        cx,
                        |c, v| c.a6.route = v,
                    ),
                ))
                .child(setting_row(
                    "Speaker volume",
                    "AT+CLVL",
                    self.level_picker("a6-clvl", (0..=8).collect(), s.speaker_volume as i32, format!("{} of 8", s.speaker_volume), cx, |c, v| {
                        c.a6.speaker_volume = v as u8
                    }),
                ))
                .child(setting_row(
                    "Receive gain",
                    "AT+VGR",
                    self.level_picker("a6-vgr", (0..=8).collect(), s.receive_gain as i32, format!("{} of 8", s.receive_gain), cx, |c, v| {
                        c.a6.receive_gain = v as u8
                    }),
                ))
                .into_any_element(),
            self.about_card(status).into_any_element(),
        ]
    }

    fn about_card(&self, status: &DeviceStatus) -> gpui::Div {
        card("About this board", None)
            .child(info_row("Model", or_dash(&status.model)))
            .child(info_row("Firmware", or_dash(&status.firmware)))
            .child(info_row("Port", or_dash(&status.port)))
            .child(info_row("SIM", sim_text(status.sim).to_string()))
            .child(info_row("Network", registration_text(status.registration).to_string()))
            .child(info_row("Operator", or_dash(&status.operator)))
            .child(info_row("Technology", or_dash(&status.network)))
            .child(info_row("Signal", signal_text(status)))
    }

    pub(super) fn render_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = self.selected;
        let cards = match kind {
            DeviceKind::Sim7600 => self.sim7600_cards(&self.config.sim7600.clone(), cx),
            DeviceKind::A6 => self.a6_cards(&self.config.a6.clone(), cx),
        };
        let saved_to = if self.demo {
            "Demo mode: changes are not saved.".to_string()
        } else {
            format!("Saved to {}", config::config_path().display())
        };

        div().id("settings-scroll").size_full().overflow_y_scroll().child(
            div()
                .max_w(px(760.))
                .mx_auto()
                .px(px(28.))
                .pt(px(24.))
                .pb(px(28.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div().flex().items_end().gap(px(12.)).child(
                        div()
                            .flex_1()
                            .child(
                                div()
                                    .text_size(px(22.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("{} settings", kind.name())),
                            )
                            .child(div().pt(px(2.)).text_size(px(12.)).text_color(hex(TEXT_MUTED)).child(format!(
                                "{} · {}. Pick the other board in the sidebar to configure it.",
                                kind.maker(),
                                kind.audio_path()
                            ))),
                    ),
                )
                .child(self.connection_banner(kind, cx))
                .children(cards)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(12.))
                                .text_color(hex(TEXT_FAINT))
                                .child(saved_to),
                        )
                        .child(button("reset-settings", "Reset to defaults", None, ButtonKind::Danger).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.update_config(cx, move |config| match kind {
                                    DeviceKind::Sim7600 => config.sim7600 = Sim7600Settings::default(),
                                    DeviceKind::A6 => config.a6 = A6Settings::default(),
                                });
                            },
                        ))),
                ),
        )
    }
}
