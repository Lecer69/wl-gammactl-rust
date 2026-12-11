//! Gamma control panel, laid out like the Quickshell `gamma` panel:
//! `Display` header, slim labelled sliders with right-aligned values, and a
//! `Reset to defaults` pill.

use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontFamily, FontId, Layout, Margin, Pos2, Rect,
    Rounding, Sense, Vec2,
};

use crate::gamma::{Params, MAX_TEMPERATURE, MIN_TEMPERATURE};

pub const TITLE: &str = "Color Control";

const PANEL: Color32 = Color32::from_rgb(0x0f, 0x0f, 0x0f);
const BORDER: Color32 = Color32::from_rgb(0x1f, 0x1f, 0x1f);
const BUTTON_HOVER: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
const BUTTON_ACTIVE: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
const TEXT: Color32 = Color32::from_rgb(0xe6, 0xe6, 0xe6);
const TEXT_DIM: Color32 = Color32::from_rgb(0x6b, 0x6b, 0x6b);
const TRACK: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x2a);
const TRACK_FILL: Color32 = Color32::from_rgb(0xbb, 0xbb, 0xbb);
const WHITE: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);

const HEADER_HEIGHT: f32 = 56.0;
const LABEL_HEIGHT: f32 = 18.0;
const TRACK_HEIGHT: f32 = 20.0;
const SECTION_GAP: f32 = 20.0;
const HANDLE_RADIUS: f32 = 6.0;

struct SliderSpec {
    label: &'static str,
    min: f64,
    max: f64,
    snap: f64,
    key_step: f64,
    decimals: usize,
    suffix: &'static str,
    logarithmic: bool,
}

const BRIGHTNESS: SliderSpec = SliderSpec {
    label: "Brightness",
    min: 0.0,
    max: 2.0,
    snap: 0.01,
    key_step: 0.02,
    decimals: 2,
    suffix: "",
    logarithmic: false,
};

const CONTRAST: SliderSpec = SliderSpec {
    label: "Contrast",
    min: 0.0,
    max: 2.0,
    snap: 0.01,
    key_step: 0.02,
    decimals: 2,
    suffix: "",
    logarithmic: false,
};

const GAMMA: SliderSpec = SliderSpec {
    label: "Gamma",
    min: 0.1,
    max: 5.0,
    snap: 0.01,
    key_step: 0.02,
    decimals: 2,
    suffix: "",
    logarithmic: false,
};

const SATURATION: SliderSpec = SliderSpec {
    label: "Saturation",
    min: 0.0,
    max: 2.0,
    snap: 0.01,
    key_step: 0.02,
    decimals: 2,
    suffix: "",
    logarithmic: false,
};

const TEMPERATURE: SliderSpec = SliderSpec {
    label: "Temperature",
    min: MIN_TEMPERATURE,
    max: MAX_TEMPERATURE,
    snap: 50.0,
    key_step: 100.0,
    decimals: 0,
    suffix: " K",
    logarithmic: true,
};

pub struct App {
    params: Params,
    on_change: Box<dyn Fn(&Params) + Send>,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext,
        initial: Params,
        on_change: impl Fn(&Params) + Send + 'static,
    ) -> Self {
        apply_style(&cc.egui_ctx);
        Self {
            params: initial,
            on_change: Box::new(on_change),
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let margin = Margin {
            left: 24.0,
            right: 24.0,
            top: 0.0,
            bottom: 24.0,
        };
        let frame = egui::Frame::none()
            .fill(PANEL)
            .inner_margin(margin);

        egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
            // Every gap below is explicit, in the reference's pixels.
            ui.spacing_mut().item_spacing = Vec2::ZERO;

            let width = ui.available_width();
            let (header, _) = ui.allocate_exact_size(Vec2::new(width, HEADER_HEIGHT), Sense::hover());
            ui.painter().text(
                Pos2::new(header.left(), header.center().y),
                Align2::LEFT_CENTER,
                TITLE,
                FontId::new(15.0, FontFamily::Proportional),
                WHITE,
            );

            ui.add_space(8.0);
            let before = self.params;

            slider(ui, &BRIGHTNESS, &mut self.params.brightness);
            ui.add_space(SECTION_GAP);
            slider(ui, &CONTRAST, &mut self.params.contrast);
            ui.add_space(SECTION_GAP);
            slider(ui, &GAMMA, &mut self.params.gamma);
            ui.add_space(SECTION_GAP);
            slider(ui, &SATURATION, &mut self.params.saturation);
            ui.add_space(SECTION_GAP);
            slider(ui, &TEMPERATURE, &mut self.params.temperature);
            ui.add_space(SECTION_GAP);

            if reset_button(ui) {
                self.params = Params::default();
            }

            if self.params != before {
                (self.on_change)(&self.params);
            }
        });
    }
}

fn slider(ui: &mut egui::Ui, spec: &SliderSpec, value: &mut f64) {
    let width = ui.available_width();

    let (label_rect, _) = ui.allocate_exact_size(Vec2::new(width, LABEL_HEIGHT), Sense::hover());
    let painter = ui.painter();
    painter.text(
        Pos2::new(label_rect.left(), label_rect.center().y),
        Align2::LEFT_CENTER,
        spec.label,
        FontId::new(13.0, FontFamily::Proportional),
        TEXT,
    );
    painter.text(
        Pos2::new(label_rect.right(), label_rect.center().y),
        Align2::RIGHT_CENTER,
        format!("{:.*}{}", spec.decimals, *value, spec.suffix),
        FontId::new(12.0, FontFamily::Proportional),
        TEXT_DIM,
    );
    ui.add_space(6.0);

    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(width, TRACK_HEIGHT), Sense::click_and_drag());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);

    // Pressing anywhere on the track seeks; dragging keeps following the pointer.
    let mut new_value = *value;
    if response.is_pointer_button_down_on()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let ratio = ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        new_value = snap(spec, from_ratio(spec, ratio));
    }
    if response.has_focus() {
        let direction = ui.input(|input| {
            input.key_pressed(egui::Key::ArrowRight) as i8
                - input.key_pressed(egui::Key::ArrowLeft) as i8
        });
        if direction != 0 {
            new_value = snap(spec, new_value + f64::from(direction) * spec.key_step);
        }
    }
    if new_value != *value {
        *value = new_value;
    }
    if response.is_pointer_button_down_on() {
        response.request_focus();
    }

    let painter = ui.painter();
    let center_y = rect.center().y;
    let track_rect = Rect::from_min_max(
        Pos2::new(rect.left(), center_y - 1.5),
        Pos2::new(rect.right(), center_y + 1.5),
    );
    painter.rect_filled(track_rect, Rounding::same(1.5), TRACK);

    let ratio = to_ratio(spec, *value);
    let handle_x = rect.left() + HANDLE_RADIUS + (rect.width() - HANDLE_RADIUS * 2.0) * ratio;
    let fill_rect = Rect::from_min_max(
        Pos2::new(rect.left(), center_y - 1.5),
        Pos2::new(handle_x, center_y + 1.5),
    );
    let focused = response.has_focus();
    painter.rect_filled(
        fill_rect,
        Rounding::same(1.5),
        if focused { WHITE } else { TRACK_FILL },
    );
    let radius = if focused {
        HANDLE_RADIUS + 1.0
    } else {
        HANDLE_RADIUS
    };
    painter.circle_filled(Pos2::new(handle_x, center_y), radius, WHITE);
}

fn reset_button(ui: &mut egui::Ui) -> bool {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), 28.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            let font = FontId::new(12.0, FontFamily::Proportional);
            let galley = ui
                .painter()
                .layout_no_wrap("Reset to defaults".to_owned(), font, TEXT);
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(galley.size().x + 24.0, 28.0), Sense::click());
            let response = response.on_hover_cursor(CursorIcon::PointingHand);

            let fill = if response.is_pointer_button_down_on() {
                BUTTON_ACTIVE
            } else if response.hovered() || response.has_focus() {
                BUTTON_HOVER
            } else {
                BORDER
            };
            let painter = ui.painter();
            painter.rect_filled(rect, Rounding::same(6.0), fill);
            painter.galley(rect.center() - galley.size() / 2.0, galley, TEXT);

            if response.clicked() {
                response.request_focus();
            }
            let keyed = response.has_focus()
                && ui.input(|input| {
                    input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Space)
                });
            response.clicked() || keyed
        },
    )
    .inner
}

fn to_ratio(spec: &SliderSpec, value: f64) -> f32 {
    let ratio = if spec.logarithmic {
        (value / spec.min).ln() / (spec.max / spec.min).ln()
    } else {
        (value - spec.min) / (spec.max - spec.min)
    };
    ratio.clamp(0.0, 1.0) as f32
}

fn from_ratio(spec: &SliderSpec, ratio: f32) -> f64 {
    let ratio = f64::from(ratio.clamp(0.0, 1.0));
    if spec.logarithmic {
        spec.min * (spec.max / spec.min).powf(ratio)
    } else {
        spec.min + ratio * (spec.max - spec.min)
    }
}

/// Clamps to the slider range, then to its step and displayed precision.
fn snap(spec: &SliderSpec, value: f64) -> f64 {
    let value = ((value / spec.snap).round() * spec.snap).clamp(spec.min, spec.max);
    let scale = 10f64.powi(spec.decimals as i32);
    (value * scale).round() / scale
}

fn apply_style(ctx: &egui::Context) {
    ctx.style_mut(|style| {
        style.visuals = egui::Visuals::dark();
        style.visuals.override_text_color = Some(TEXT);
        style.visuals.window_fill = PANEL;
        style.visuals.panel_fill = PANEL;
        style.visuals.extreme_bg_color = PANEL;
    });
}
