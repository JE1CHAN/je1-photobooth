use eframe::egui;
use egui::{Align2, Color32, FontId, RichText};
use nokhwa::{
    pixel_format::RgbFormat,
    utils::{CameraIndex, RequestedFormat, RequestedFormatType},
    Camera,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const BROWN: Color32 = Color32::from_rgb(59, 42, 32);
const TAN: Color32 = Color32::from_rgb(214, 190, 160);
const CREAM: Color32 = Color32::from_rgb(250, 247, 242);

type Frame = Arc<Mutex<Option<([usize; 2], Vec<u8>)>>>;

#[derive(Clone, Copy, PartialEq)]
enum Screen { Welcome, Layout, Style, Shoot, Pick, Done }

#[derive(Clone, Copy, PartialEq)]
enum Layout { Strip4, Strip2, Grid6 }

impl Layout {
    fn count(self) -> usize {
        match self { Layout::Strip4 => 4, Layout::Strip2 => 2, Layout::Grid6 => 6 }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Filter { Original, Grayscale, Sepia }

struct Shot {
    size: [usize; 2],
    rgb: Vec<u8>,
    tex: egui::TextureHandle,
}

struct JE1App {
    latest: Frame,
    live: Option<egui::TextureHandle>,
    last_px: Option<([usize; 2], Vec<u8>)>,
    screen: Screen,
    layout: Layout,
    filter: Filter,
    shots: Vec<Shot>,
    countdown_start: Instant,
    flash: Option<Instant>,
    retake: Option<usize>,
    composed: Option<image::RgbImage>,
    strip_tex: Option<egui::TextureHandle>,
    status: String,
}

// ---------- helpers ----------

fn start_camera(latest: Frame, ctx: egui::Context) {
    std::thread::spawn(move || {
        let fmt = RequestedFormat::new::<RgbFormat>(RequestedFormatType::AbsoluteHighestFrameRate);
        let mut cam = Camera::new(CameraIndex::Index(0), fmt).expect("camera not found");
        cam.open_stream().expect("cannot open stream");
        loop {
            if let Ok(buf) = cam.frame() {
                if let Ok(img) = buf.decode_image::<RgbFormat>() {
                    let size = [img.width() as usize, img.height() as usize];
                    *latest.lock().unwrap() = Some((size, img.into_raw()));
                    ctx.request_repaint();
                }
            }
        }
    });
}

fn apply_filter(f: Filter, px: &mut [u8]) {
    match f {
        Filter::Original => {}
        Filter::Grayscale => {
            for c in px.chunks_exact_mut(3) {
                let y = (0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32) as u8;
                c[0] = y;
                c[1] = y;
                c[2] = y;
            }
        }
        Filter::Sepia => {
            for c in px.chunks_exact_mut(3) {
                let (r, g, b) = (c[0] as f32, c[1] as f32, c[2] as f32);
                c[0] = (0.393 * r + 0.769 * g + 0.189 * b).min(255.0) as u8;
                c[1] = (0.349 * r + 0.686 * g + 0.168 * b).min(255.0) as u8;
                c[2] = (0.272 * r + 0.534 * g + 0.131 * b).min(255.0) as u8;
            }
        }
    }
}

fn fit(size: egui::Vec2, max_w: f32, max_h: f32) -> egui::Vec2 {
    let scale = (max_w / size.x).min(max_h / size.y);
    size * scale
}

fn big_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add_sized(
        [260.0, 64.0],
        egui::Button::new(RichText::new(text).size(24.0).color(Color32::WHITE))
            .fill(BROWN)
            .rounding(32.0),
    )
}

fn choice(ui: &mut egui::Ui, text: &str, selected: bool, size: [f32; 2]) -> egui::Response {
    let (fill, txt) = if selected { (BROWN, Color32::WHITE) } else { (Color32::WHITE, BROWN) };
    ui.add_sized(
        size,
        egui::Button::new(RichText::new(text).size(22.0).color(txt))
            .fill(fill)
            .rounding(16.0)
            .stroke(egui::Stroke::new(2.0, BROWN)),
    )
}

fn center_row(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
        add(ui);
    });
}

fn step_bar(ui: &mut egui::Ui, current: usize) {
    let steps = ["LAYOUT", "STYLE", "SHOOT", "PICK"];
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - 520.0) / 2.0).max(0.0));
        for (i, s) in steps.iter().enumerate() {
            let fill = if i == current {
                BROWN
            } else if i < current {
                TAN
            } else {
                Color32::from_gray(230)
            };
            let txt = if i == current { Color32::WHITE } else { BROWN };
            egui::Frame::none()
                .fill(fill)
                .rounding(16.0)
                .inner_margin(egui::Margin::symmetric(14.0, 6.0))
                .show(ui, |ui| {
                    ui.label(RichText::new(format!("{} {}", i + 1, s)).size(16.0).color(txt));
                });
        }
    });
    ui.add_space(12.0);
}

fn compose(shots: &[Shot], layout: Layout) -> image::RgbImage {
    let cols: u32 = if layout == Layout::Grid6 { 2 } else { 1 };
    let rows = (shots.len() as u32 + cols - 1) / cols;
    let (cell_w, pad, footer) = (500u32, 30u32, 140u32);
    let ar = shots[0].size[1] as f32 / shots[0].size[0] as f32;
    let cell_h = (cell_w as f32 * ar) as u32;
    let w = cols * cell_w + (cols + 1) * pad;
    let h = rows * cell_h + (rows + 1) * pad + footer;
    let mut canvas = image::RgbImage::from_pixel(w, h, image::Rgb([255, 255, 255]));
    for (i, s) in shots.iter().enumerate() {
        if let Some(img) = image::RgbImage::from_raw(s.size[0] as u32, s.size[1] as u32, s.rgb.clone()) {
            let small = image::imageops::resize(&img, cell_w, cell_h, image::imageops::FilterType::Triangle);
            let c = i as u32 % cols;
            let r = i as u32 / cols;
            let x = pad + c * (cell_w + pad);
            let y = pad + r * (cell_h + pad);
            image::imageops::overlay(&mut canvas, &small, x as i64, y as i64);
        }
    }
    canvas
}

fn save_strip(img: &image::RgbImage) -> Result<String, String> {
    std::fs::create_dir_all("photos").map_err(|e| e.to_string())?;
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = format!("photos/JE1_{}.jpg", t);
    img.save(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

// ---------- app ----------

impl JE1App {
    fn new(latest: Frame) -> Self {
        Self {
            latest,
            live: None,
            last_px: None,
            screen: Screen::Welcome,
            layout: Layout::Strip4,
            filter: Filter::Original,
            shots: Vec::new(),
            countdown_start: Instant::now(),
            flash: None,
            retake: None,
            composed: None,
            strip_tex: None,
            status: String::new(),
        }
    }

    fn pull_frame(&mut self, ctx: &egui::Context) {
        let frame = self.latest.lock().unwrap().take();
        if let Some((size, mut px)) = frame {
            apply_filter(self.filter, &mut px);
            let img = egui::ColorImage::from_rgb(size, &px);
            match &mut self.live {
                Some(t) => t.set(img, egui::TextureOptions::default()),
                None => self.live = Some(ctx.load_texture("cam", img, egui::TextureOptions::default())),
            }
            self.last_px = Some((size, px));
        }
    }

    fn preview(&self, ui: &mut egui::Ui, max_w: f32, max_h: f32) -> Option<egui::Rect> {
        match &self.live {
            Some(t) => {
                let size = fit(t.size_vec2(), max_w, max_h);
                let r = ui.add(egui::Image::new(t).fit_to_exact_size(size).rounding(12.0));
                Some(r.rect)
            }
            None => {
                ui.label("Starting camera...");
                None
            }
        }
    }

    fn start_session(&mut self) {
        self.shots.clear();
        self.retake = None;
        self.countdown_start = Instant::now();
        self.screen = Screen::Shoot;
    }

    fn capture(&mut self, ctx: &egui::Context) {
        if let Some((size, px)) = self.last_px.clone() {
            let img = egui::ColorImage::from_rgb(size, &px);
            let tex = ctx.load_texture("shot", img, egui::TextureOptions::default());
            let shot = Shot { size, rgb: px, tex };
            match self.retake.take() {
                Some(i) => {
                    self.shots[i] = shot;
                    self.screen = Screen::Pick;
                }
                None => {
                    self.shots.push(shot);
                    if self.shots.len() >= self.layout.count() {
                        self.screen = Screen::Pick;
                    }
                }
            }
            self.flash = Some(Instant::now());
        }
        self.countdown_start = Instant::now();
    }

    fn go_done(&mut self, ctx: &egui::Context) {
        if self.shots.is_empty() {
            return;
        }
        let img = compose(&self.shots, self.layout);
        let size = [img.width() as usize, img.height() as usize];
        let color = egui::ColorImage::from_rgb(size, img.as_raw());
        self.strip_tex = Some(ctx.load_texture("strip", color, egui::TextureOptions::default()));
        self.composed = Some(img);
        self.status.clear();
        self.screen = Screen::Done;
    }

    // ----- screens -----

    fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(10.0);
            ui.label(RichText::new("JE1").size(96.0).strong().color(BROWN));
            ui.label(RichText::new("PHOTO BOOTH").size(28.0).color(BROWN));
            ui.add_space(16.0);
            self.preview(ui, 640.0, 360.0);
            ui.add_space(20.0);
            if big_button(ui, "TOUCH TO START").clicked() {
                self.screen = Screen::Layout;
            }
            ui.add_space(12.0);
            ui.label(RichText::new("DON'T BLINK OR YOU'LL MISS THE POSE").size(16.0).color(BROWN));
        });
    }

    fn layout_screen(&mut self, ui: &mut egui::Ui) {
        step_bar(ui, 0);
        ui.vertical_centered(|ui| {
            ui.add_space(30.0);
            ui.label(RichText::new("CHOOSE YOUR LAYOUT").size(36.0).color(BROWN));
            ui.add_space(30.0);
            center_row(ui, 700.0, |ui| {
                let items = [
                    (Layout::Strip4, "4 CUTS\nVertical strip"),
                    (Layout::Strip2, "2 CUTS\nVertical strip"),
                    (Layout::Grid6, "6 CUTS\nGrid"),
                ];
                for (l, name) in items {
                    if choice(ui, name, self.layout == l, [220.0, 160.0]).clicked() {
                        self.layout = l;
                    }
                }
            });
            ui.add_space(40.0);
            center_row(ui, 540.0, |ui| {
                if big_button(ui, "BACK").clicked() {
                    self.screen = Screen::Welcome;
                }
                if big_button(ui, "NEXT").clicked() {
                    self.screen = Screen::Style;
                }
            });
        });
    }

    fn style_screen(&mut self, ui: &mut egui::Ui) {
        step_bar(ui, 1);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("CHOOSE YOUR STYLE!").size(36.0).color(BROWN));
            ui.add_space(16.0);
        });
        center_row(ui, 940.0, |ui| {
            self.preview(ui, 640.0, 400.0);
            ui.vertical(|ui| {
                ui.add_space(20.0);
                let items = [
                    (Filter::Original, "ORIGINAL"),
                    (Filter::Grayscale, "GRAYSCALE"),
                    (Filter::Sepia, "SEPIA"),
                ];
                for (f, name) in items {
                    if choice(ui, name, self.filter == f, [240.0, 70.0]).clicked() {
                        self.filter = f;
                    }
                    ui.add_space(8.0);
                }
            });
        });
        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            center_row(ui, 540.0, |ui| {
                if big_button(ui, "BACK").clicked() {
                    self.screen = Screen::Layout;
                }
                if big_button(ui, "START").clicked() {
                    self.start_session();
                }
            });
        });
    }

    fn shoot(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        step_bar(ui, 2);
        let total = self.layout.count();
        let target = self.retake.unwrap_or(self.shots.len());
        let elapsed = self.countdown_start.elapsed().as_secs_f32();
        let remaining = 3 - (elapsed as i32);

        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(format!("PHOTO {} / {}", target + 1, total))
                    .size(28.0)
                    .color(BROWN),
            );
            ui.add_space(8.0);
            if let Some(rect) = self.preview(ui, 760.0, 420.0) {
                if remaining > 0 {
                    ui.painter().circle_filled(rect.center(), 110.0, Color32::from_black_alpha(130));
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        remaining.to_string(),
                        FontId::proportional(160.0),
                        Color32::WHITE,
                    );
                }
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                for s in &self.shots {
                    let size = fit(s.tex.size_vec2(), 120.0, 90.0);
                    ui.add(egui::Image::new(&s.tex).fit_to_exact_size(size).rounding(6.0));
                }
            });
        });

        if elapsed >= 3.0 {
            self.capture(ctx);
        }
        ctx.request_repaint_after(Duration::from_millis(33));
    }

    fn pick(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        step_bar(ui, 3);
        let mut retake = None;
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("TOUCH A PHOTO TO RETAKE IT").size(28.0).color(BROWN));
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                for (i, s) in self.shots.iter().enumerate() {
                    let size = fit(s.tex.size_vec2(), 260.0, 200.0);
                    ui.vertical(|ui| {
                        let btn = egui::ImageButton::new(egui::Image::new(&s.tex).fit_to_exact_size(size));
                        if ui.add(btn).clicked() {
                            retake = Some(i);
                        }
                        ui.label(RichText::new(format!("Photo {}", i + 1)).color(BROWN));
                    });
                }
            });
            ui.add_space(20.0);
            center_row(ui, 540.0, |ui| {
                if big_button(ui, "START OVER").clicked() {
                    self.screen = Screen::Welcome;
                }
                if big_button(ui, "NEXT").clicked() {
                    self.go_done(ctx);
                }
            });
        });
        if let Some(i) = retake {
            self.retake = Some(i);
            self.countdown_start = Instant::now();
            self.screen = Screen::Shoot;
        }
    }

    fn done(&mut self, ui: &mut egui::Ui) {
        step_bar(ui, 4);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("YOUR PHOTOS ARE READY!").size(32.0).color(BROWN));
            ui.add_space(10.0);
            if let Some(t) = &self.strip_tex {
                ui.add(egui::Image::new(t).fit_to_exact_size(fit(t.size_vec2(), 360.0, 440.0)));
            }
            ui.add_space(6.0);
            if !self.status.is_empty() {
                ui.label(RichText::new(&self.status).color(BROWN));
            }
            ui.add_space(6.0);
            center_row(ui, 840.0, |ui| {
                if big_button(ui, "SAVE").clicked() {
                    self.status = match &self.composed {
                        Some(img) => match save_strip(img) {
                            Ok(p) => format!("Saved: {}", p),
                            Err(e) => format!("Save failed: {}", e),
                        },
                        None => "Nothing to save".to_string(),
                    };
                }
                ui.add_enabled(
                    false,
                    egui::Button::new(RichText::new("PRINT (soon)").size(24.0))
                        .min_size(egui::vec2(260.0, 64.0))
                        .rounding(32.0),
                );
                if big_button(ui, "FINISH").clicked() {
                    self.screen = Screen::Welcome;
                }
            });
        });
    }
}

impl eframe::App for JE1App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        self.pull_frame(ctx);

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(CREAM).inner_margin(24.0))
            .show(ctx, |ui| match self.screen {
                Screen::Welcome => self.welcome(ui),
                Screen::Layout => self.layout_screen(ui),
                Screen::Style => self.style_screen(ui),
                Screen::Shoot => self.shoot(ui, ctx),
                Screen::Pick => self.pick(ui, ctx),
                Screen::Done => self.done(ui),
            });

        // white camera flash
        if let Some(t) = self.flash {
            let e = t.elapsed().as_secs_f32();
            if e < 0.25 {
                let alpha = (255.0 * (1.0 - e / 0.25)) as u8;
                let painter = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Foreground,
                    egui::Id::new("flash"),
                ));
                painter.rect_filled(ctx.screen_rect(), 0.0, Color32::from_white_alpha(alpha));
                ctx.request_repaint();
            } else {
                self.flash = None;
            }
        }
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 760.0])
            .with_title("JE1 Booth"),
        ..Default::default()
    };
    eframe::run_native(
        "JE1 Booth",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            let latest: Frame = Arc::new(Mutex::new(None));
            start_camera(latest.clone(), cc.egui_ctx.clone());
            Ok(Box::new(JE1App::new(latest)))
        }),
    )
}