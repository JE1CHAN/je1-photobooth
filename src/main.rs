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
const MIRROR: bool = true; // flip camera horizontally (preview + saved photos)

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

// ---------- camera + image helpers ----------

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

fn mirror(width: usize, px: &mut [u8]) {
    for row in px.chunks_exact_mut(width * 3) {
        for x in 0..width / 2 {
            let a = x * 3;
            let b = (width - 1 - x) * 3;
            for k in 0..3 {
                row.swap(a + k, b + k);
            }
        }
    }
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

// ---------- UI helpers ----------

fn fit(size: egui::Vec2, max_w: f32, max_h: f32) -> egui::Vec2 {
    let scale = (max_w / size.x).min(max_h / size.y);
    size * scale
}

fn glow(painter: &egui::Painter, rect: egui::Rect, radius: f32, t: f32) {
    if t <= 0.01 {
        return;
    }
    for i in (1..=6).rev() {
        let g = i as f32 * 3.0;
        let a = (70.0 * t * (1.0 - i as f32 / 7.0)) as u8;
        painter.rect_filled(
            rect.expand(g),
            radius + g,
            Color32::from_rgba_unmultiplied(230, 160, 90, a),
        );
    }
}

fn draw_button(
    ui: &mut egui::Ui,
    text: &str,
    size: egui::Vec2,
    radius: f32,
    text_size: f32,
    filled: bool,
    idle_glow: f32,
    enabled: bool,
) -> egui::Response {
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let resp = if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    let hover_t = if enabled {
        ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15)
    } else {
        0.0
    };
    let pressed = enabled && resp.is_pointer_button_down_on();
    let r = if pressed { rect.shrink(3.0) } else { rect.expand(2.0 * hover_t) };
    let glow_t = idle_glow + (1.0 - idle_glow) * hover_t;

    let (fill, txt, stroke) = if !enabled {
        (
            Color32::from_gray(235),
            Color32::from_gray(150),
            egui::Stroke::new(2.0_f32, Color32::from_gray(205)),
        )
    } else if filled {
        (
            BROWN.lerp_to_gamma(Color32::from_rgb(110, 76, 54), hover_t),
            Color32::WHITE,
            egui::Stroke::NONE,
        )
    } else {
        (
            Color32::WHITE.lerp_to_gamma(Color32::from_rgb(250, 236, 218), hover_t),
            BROWN,
            egui::Stroke::new(2.0_f32, BROWN),
        )
    };

    let painter = ui.painter();
    if enabled {
        glow(painter, r, radius, glow_t);
    }
    painter.rect_filled(r, radius, fill);
    painter.rect_stroke(r, radius, stroke);

    let lines: Vec<&str> = text.lines().collect();
    let line_h = text_size * 1.25;
    let total = line_h * lines.len() as f32;
    let mut y = r.center().y - total / 2.0 + line_h / 2.0;
    for l in lines {
        painter.text(
            egui::pos2(r.center().x, y),
            Align2::CENTER_CENTER,
            l,
            FontId::proportional(text_size),
            txt,
        );
        y += line_h;
    }
    resp
}

fn big_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    draw_button(ui, text, egui::vec2(260.0, 64.0), 32.0, 24.0, true, 0.0, true)
}

fn choice(ui: &mut egui::Ui, text: &str, selected: bool, size: egui::Vec2) -> egui::Response {
    let idle = if selected { 0.55 } else { 0.0 };
    draw_button(ui, text, size, 16.0, 24.0, selected, idle, true)
}

fn photo_card(ui: &mut egui::Ui, tex: &egui::TextureHandle, img_size: egui::Vec2, label: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(img_size.x, img_size.y + 30.0),
        egui::Sense::click(),
    );
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15);
    let img_rect = egui::Rect::from_min_size(rect.min, img_size);

    glow(ui.painter(), img_rect.expand(4.0), 10.0, t);
    ui.painter().rect_filled(img_rect.expand(4.0), 10.0, Color32::WHITE);
    egui::Image::new(tex).rounding(8.0).paint_at(ui, img_rect);
    if t > 0.0 {
        ui.painter()
            .rect_filled(img_rect, 8.0, Color32::from_black_alpha((120.0 * t) as u8));
        ui.painter().text(
            img_rect.center(),
            Align2::CENTER_CENTER,
            "RETAKE",
            FontId::proportional(30.0),
            Color32::from_white_alpha((255.0 * t) as u8),
        );
    }
    ui.painter().text(
        egui::pos2(rect.center().x, rect.max.y - 12.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(18.0),
        BROWN,
    );
    resp
}

fn center_row(ui: &mut egui::Ui, widths: &[f32], add: impl FnOnce(&mut egui::Ui)) {
    let spacing = ui.spacing().item_spacing.x;
    let total: f32 = widths.iter().sum::<f32>() + spacing * widths.len().saturating_sub(1) as f32;
    ui.horizontal(|ui| {
        ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
        add(ui);
    });
}

fn step_bar(ui: &mut egui::Ui, current: usize) {
    ui.add_space(8.0);
    let steps = ["LAYOUT", "STYLE", "SHOOT", "PICK"];
    let font = FontId::proportional(20.0);
    let pad = egui::vec2(18.0, 8.0);
    let gap = 10.0;
    

    let galleys: Vec<_> = steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let color = if i == current { Color32::WHITE } else { BROWN };
            ui.painter()
                .layout_no_wrap(format!("{} {}", i + 1, s), font.clone(), color)
        })
        .collect();

    let total: f32 = galleys.iter().map(|g| g.size().x + pad.x * 2.0).sum::<f32>()
        + gap * (galleys.len() - 1) as f32;
    let h = galleys[0].size().y + pad.y * 2.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), h), egui::Sense::hover());

    let mut x = rect.center().x - total / 2.0;
    for (i, g) in galleys.into_iter().enumerate() {
        let w = g.size().x + pad.x * 2.0;
        let pill = egui::Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(w, h));
        let fill = if i == current {
            BROWN
        } else if i < current {
            TAN
        } else {
            Color32::from_gray(230)
        };
        if i == current {
            glow(ui.painter(), pill, h / 2.0, 0.6);
        }
        ui.painter().rect_filled(pill, h / 2.0, fill);
        ui.painter().galley(pill.center() - g.size() / 2.0, g, Color32::WHITE);
        x += w + gap;
    }
    ui.add_space(14.0);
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
            if MIRROR {
                mirror(size[0], &mut px);
            }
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
                let r = ui.add(egui::Image::new(t).fit_to_exact_size(size).rounding(14.0));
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
            ui.add_space(6.0);
            ui.label(RichText::new("JE1").size(96.0).strong().color(BROWN));
            ui.label(RichText::new("PHOTO BOOTH").size(30.0).color(BROWN));
            ui.add_space(14.0);
            self.preview(ui, 560.0, 315.0);
            ui.add_space(18.0);
            if big_button(ui, "TOUCH TO START").clicked() {
                self.screen = Screen::Layout;
            }
            ui.add_space(10.0);
            ui.label(RichText::new("DON'T BLINK OR YOU'LL MISS THE POSE").size(18.0).color(BROWN));
        });
    }

    fn layout_screen(&mut self, ui: &mut egui::Ui) {
        step_bar(ui, 0);
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);
            ui.label(RichText::new("CHOOSE YOUR LAYOUT").size(44.0).color(BROWN));
            ui.add_space(40.0);
            center_row(ui, &[250.0, 250.0, 250.0], |ui| {
                let items = [
                    (Layout::Strip4, "4 CUTS\nVertical strip"),
                    (Layout::Strip2, "2 CUTS\nVertical strip"),
                    (Layout::Grid6, "6 CUTS\nGrid"),
                ];
                for (l, name) in items {
                    if choice(ui, name, self.layout == l, egui::vec2(250.0, 180.0)).clicked() {
                        self.layout = l;
                    }
                }
            });
            ui.add_space(50.0);
            center_row(ui, &[260.0, 260.0], |ui| {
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
        let psize = self
            .live
            .as_ref()
            .map(|t| fit(t.size_vec2(), 700.0, 420.0))
            .unwrap_or(egui::vec2(700.0, 394.0));
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("CHOOSE YOUR STYLE!").size(40.0).color(BROWN));
            ui.add_space(16.0);
            center_row(ui, &[psize.x, 260.0], |ui| {
                self.preview(ui, 700.0, 420.0);
                ui.vertical(|ui| {
                    ui.add_space(20.0);
                    let items = [
                        (Filter::Original, "ORIGINAL"),
                        (Filter::Grayscale, "GRAYSCALE"),
                        (Filter::Sepia, "SEPIA"),
                    ];
                    for (f, name) in items {
                        if choice(ui, name, self.filter == f, egui::vec2(260.0, 76.0)).clicked() {
                            self.filter = f;
                        }
                        ui.add_space(8.0);
                    }
                });
            });
            ui.add_space(20.0);
            center_row(ui, &[260.0, 260.0], |ui| {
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
        let widths: Vec<f32> = self
            .shots
            .iter()
            .map(|s| fit(s.tex.size_vec2(), 130.0, 98.0).x)
            .collect();

        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(format!("PHOTO {} / {}", target + 1, total))
                    .size(32.0)
                    .color(BROWN),
            );
            ui.add_space(8.0);
            if let Some(rect) = self.preview(ui, 820.0, 440.0) {
                if remaining > 0 {
                    ui.painter().circle_filled(rect.center(), 130.0, Color32::from_black_alpha(130));
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        remaining.to_string(),
                        FontId::proportional(200.0),
                        Color32::WHITE,
                    );
                }
            }
            ui.add_space(10.0);
            center_row(ui, &widths, |ui| {
                for s in &self.shots {
                    let size = fit(s.tex.size_vec2(), 130.0, 98.0);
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
        let (cols, w, h) = match self.layout {
            Layout::Strip2 => (2usize, 420.0_f32, 320.0_f32),
            Layout::Strip4 => (4usize, 270.0_f32, 205.0_f32),
            Layout::Grid6 => (3usize, 300.0_f32, 200.0_f32),
        };
        let tsize = self
            .shots
            .first()
            .map(|s| fit(s.tex.size_vec2(), w, h))
            .unwrap_or(egui::vec2(w, h));
        ui.spacing_mut().item_spacing = egui::vec2(20.0, 14.0);

        ui.vertical_centered(|ui| {
            ui.label(RichText::new("TOUCH A PHOTO TO RETAKE IT").size(36.0).color(BROWN));
            ui.add_space(10.0);
            for (r, chunk) in self.shots.chunks(cols).enumerate() {
                let widths = vec![tsize.x; chunk.len()];
                center_row(ui, &widths, |ui| {
                    for (c, s) in chunk.iter().enumerate() {
                        let idx = r * cols + c;
                        if photo_card(ui, &s.tex, tsize, &format!("Photo {}", idx + 1)).clicked() {
                            retake = Some(idx);
                        }
                    }
                });
            }
            ui.add_space(10.0);
            center_row(ui, &[260.0, 260.0], |ui| {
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
            ui.label(RichText::new("YOUR PHOTOS ARE READY!").size(36.0).color(BROWN));
            ui.add_space(10.0);
            if let Some(t) = &self.strip_tex {
                ui.add(
                    egui::Image::new(t)
                        .fit_to_exact_size(fit(t.size_vec2(), 400.0, 410.0))
                        .rounding(6.0),
                );
            }
            ui.add_space(6.0);
            if !self.status.is_empty() {
                ui.label(RichText::new(&self.status).size(18.0).color(BROWN));
            }
            ui.add_space(6.0);
            center_row(ui, &[260.0, 260.0, 260.0], |ui| {
                if big_button(ui, "SAVE").clicked() {
                    self.status = match &self.composed {
                        Some(img) => match save_strip(img) {
                            Ok(p) => format!("Saved: {}", p),
                            Err(e) => format!("Save failed: {}", e),
                        },
                        None => "Nothing to save".to_string(),
                    };
                }
                draw_button(ui, "PRINT (soon)", egui::vec2(260.0, 64.0), 32.0, 24.0, false, 0.0, false);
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
            .with_inner_size([1400.0, 900.0])
            .with_title("JE1 Booth"),
        centered: true,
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