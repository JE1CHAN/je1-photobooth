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
const MIRROR: bool = true; // flip camera horizontally
const COUNTDOWN_SECS: f32 = 5.0;

const PAD: u32 = 40;
const FOOTER: u32 = 150;
const CELL_W: u32 = 500;

const FRAME_COLORS: [(&str, [u8; 3]); 10] = [
    ("White", [255, 255, 255]),
    ("Cream", [250, 243, 230]),
    ("Black", [30, 30, 30]),
    ("Pink", [248, 200, 220]),
    ("Sky", [190, 225, 245]),
    ("Yellow", [250, 232, 160]),
    ("Lavender", [215, 200, 240]),
    ("Mint", [200, 235, 215]),
    ("Navy", [28, 44, 90]),
    ("Brown", [59, 42, 32]),
];

type Frame = Arc<Mutex<Option<([usize; 2], Vec<u8>)>>>;

#[derive(Clone, Copy, PartialEq)]
enum Screen { Welcome, Layout, Style, Shoot, Pick, Edit, Done }

#[derive(Clone, Copy, PartialEq)]
enum Layout { Strip4, Strip2, Grid6 }

impl Layout {
    fn count(self) -> usize {
        match self { Layout::Strip4 => 4, Layout::Strip2 => 2, Layout::Grid6 => 6 }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Filter { Original, Grayscale, Sepia, Noir, Warm, Cool, Vivid, Fade, Rose, Dream }

impl Filter {
    const ALL: [Filter; 10] = [
        Filter::Original, Filter::Grayscale, Filter::Sepia, Filter::Noir, Filter::Warm,
        Filter::Cool, Filter::Vivid, Filter::Fade, Filter::Rose, Filter::Dream,
    ];
    fn name(self) -> &'static str {
        match self {
            Filter::Original => "ORIGINAL",
            Filter::Grayscale => "GRAY",
            Filter::Sepia => "SEPIA",
            Filter::Noir => "NOIR",
            Filter::Warm => "WARM",
            Filter::Cool => "COOL",
            Filter::Vivid => "VIVID",
            Filter::Fade => "FADE",
            Filter::Rose => "ROSE",
            Filter::Dream => "DREAM",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Design { Plain, Dots, Stripes, Checker, Film }

#[derive(Clone, Copy, PartialEq)]
enum DatePos { Footer, OnPhoto, Off }

#[derive(Clone, Copy)]
struct FrameStyle {
    color: [u8; 3],
    design: Design,
    stickers: bool,
}

struct Shot {
    size: [usize; 2],
    raw: Vec<u8>,  // original camera pixels (mirrored, no filter)
    out: Vec<u8>,  // with filter + flip applied
    filter: Filter,
    flip: bool,
    tex: egui::TextureHandle,
}

impl Shot {
    fn new(ctx: &egui::Context, size: [usize; 2], raw: Vec<u8>, filter: Filter) -> Self {
        let out = render(size[0], &raw, filter, false);
        let tex = ctx.load_texture(
            "shot",
            egui::ColorImage::from_rgb(size, &out),
            egui::TextureOptions::default(),
        );
        Shot { size, raw, out, filter, flip: false, tex }
    }

    fn rebuild(&mut self) {
        self.out = render(self.size[0], &self.raw, self.filter, self.flip);
        self.tex.set(
            egui::ColorImage::from_rgb(self.size, &self.out),
            egui::TextureOptions::default(),
        );
    }
}

#[derive(Clone)]
struct Geo {
    w: u32,
    h: u32,
    cells: Vec<(u32, u32, u32, u32)>,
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
    geo: Option<Geo>,
    status: String,
    selected: usize,
    thumbs: Vec<egui::TextureHandle>,
    thumbs_key: Option<(usize, bool)>,
    dirty: bool,
    frame: FrameStyle,
    date_pos: DatePos,
    date_text: String,
    stickers: Vec<image::RgbaImage>,
}

// ---------- camera + pixel helpers ----------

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
    if f == Filter::Original {
        return;
    }
    for c in px.chunks_exact_mut(3) {
        let (r, g, b) = (c[0] as f32, c[1] as f32, c[2] as f32);
        let y = 0.299 * r + 0.587 * g + 0.114 * b;
        let (nr, ng, nb) = match f {
            Filter::Original => (r, g, b),
            Filter::Grayscale => (y, y, y),
            Filter::Sepia => (
                0.393 * r + 0.769 * g + 0.189 * b,
                0.349 * r + 0.686 * g + 0.168 * b,
                0.272 * r + 0.534 * g + 0.131 * b,
            ),
            Filter::Noir => {
                let v = ((y / 255.0 - 0.5) * 1.5 + 0.5) * 255.0;
                (v, v, v)
            }
            Filter::Warm => (r * 1.10 + 10.0, g * 1.02, b * 0.88),
            Filter::Cool => (r * 0.90, g, b * 1.12 + 8.0),
            Filter::Vivid => {
                let k = 1.45_f32;
                (y + (r - y) * k, y + (g - y) * k, y + (b - y) * k)
            }
            Filter::Fade => (r * 0.85 + 38.0, g * 0.85 + 38.0, b * 0.85 + 40.0),
            Filter::Rose => (r * 1.05 + 18.0, g * 0.98 + 4.0, b * 1.02 + 14.0),
            Filter::Dream => (r * 0.95 + 14.0, g * 0.93 + 10.0, b * 1.05 + 26.0),
        };
        c[0] = nr.clamp(0.0, 255.0) as u8;
        c[1] = ng.clamp(0.0, 255.0) as u8;
        c[2] = nb.clamp(0.0, 255.0) as u8;
    }
}

fn render(width: usize, raw: &[u8], filter: Filter, flip: bool) -> Vec<u8> {
    let mut v = raw.to_vec();
    if flip {
        mirror(width, &mut v);
    }
    apply_filter(filter, &mut v);
    v
}

fn today() -> String {
    chrono::Local::now().format("%d.%m.%Y").to_string()
}

// ---------- strip drawing (saved image) ----------

fn shade(c: [u8; 3], d: i32) -> image::Rgb<u8> {
    image::Rgb([
        (c[0] as i32 + d).clamp(0, 255) as u8,
        (c[1] as i32 + d).clamp(0, 255) as u8,
        (c[2] as i32 + d).clamp(0, 255) as u8,
    ])
}

fn fill_rect(c: &mut image::RgbImage, x: i32, y: i32, w: u32, h: u32, col: image::Rgb<u8>) {
    let (cw, ch) = (c.width() as i32, c.height() as i32);
    for yy in y.max(0)..(y + h as i32).min(ch) {
        for xx in x.max(0)..(x + w as i32).min(cw) {
            c.put_pixel(xx as u32, yy as u32, col);
        }
    }
}

fn fill_circle(c: &mut image::RgbImage, cx: i32, cy: i32, r: i32, col: image::Rgb<u8>) {
    for dy in -r..=r {
        let span = ((r * r - dy * dy) as f32).sqrt() as i32;
        fill_rect(c, cx - span, cy + dy, (span * 2 + 1) as u32, 1, col);
    }
}

fn fill_diamond(c: &mut image::RgbImage, cx: i32, cy: i32, r: i32, col: image::Rgb<u8>) {
    for dy in -r..=r {
        let span = r - dy.abs();
        fill_rect(c, cx - span, cy + dy, (span * 2 + 1) as u32, 1, col);
    }
}

fn glyph(c: char) -> [u8; 7] {
    match c {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        '.' => [0, 0, 0, 0, 0, 0b01100, 0b01100],
        '-' => [0, 0, 0, 0b11111, 0, 0, 0],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        _ => [0; 7],
    }
}

fn text_width(t: &str, scale: u32) -> u32 {
    let n = t.chars().count() as u32;
    if n == 0 { 0 } else { n * 6 * scale - scale }
}

fn draw_text(c: &mut image::RgbImage, t: &str, x: i32, y: i32, scale: u32, col: image::Rgb<u8>) {
    let mut cx = x;
    for ch in t.chars() {
        let g = glyph(ch);
        for (row, bits) in g.iter().enumerate() {
            let bits = *bits;
            for colm in 0..5u32 {
                if bits & (1u8 << (4 - colm)) != 0 {
                    fill_rect(
                        c,
                        cx + (colm * scale) as i32,
                        y + (row as u32 * scale) as i32,
                        scale,
                        scale,
                        col,
                    );
                }
            }
        }
        cx += (6 * scale) as i32;
    }
}

fn blend(canvas: &mut image::RgbImage, st: &image::RgbaImage, x: i32, y: i32) {
    for (sx, sy, p) in st.enumerate_pixels() {
        let a = p[3] as f32 / 255.0;
        if a <= 0.0 {
            continue;
        }
        let cx = x + sx as i32;
        let cy = y + sy as i32;
        if cx < 0 || cy < 0 || cx >= canvas.width() as i32 || cy >= canvas.height() as i32 {
            continue;
        }
        let d = canvas.get_pixel_mut(cx as u32, cy as u32);
        for k in 0..3 {
            d[k] = (p[k] as f32 * a + d[k] as f32 * (1.0 - a)) as u8;
        }
    }
}

fn load_stickers() -> Vec<image::RgbaImage> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir("stickers") {
        let mut paths: Vec<_> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .map(|x| x.eq_ignore_ascii_case("png"))
                    .unwrap_or(false)
            })
            .collect();
        paths.sort();
        for p in paths {
            if let Ok(img) = image::open(&p) {
                v.push(img.to_rgba8());
            }
        }
    }
    v
}

fn geometry(n: usize, layout: Layout, aspect: f32) -> Geo {
    let cols: u32 = if layout == Layout::Grid6 { 2 } else { 1 };
    let n32 = n as u32;
    let rows = (n32 + cols - 1) / cols;
    let cell_h = (CELL_W as f32 * aspect) as u32;
    let w = cols * CELL_W + (cols + 1) * PAD;
    let h = rows * cell_h + (rows + 1) * PAD + FOOTER;
    let cells = (0..n32)
        .map(|i| {
            let c = i % cols;
            let r = i / cols;
            (PAD + c * (CELL_W + PAD), PAD + r * (cell_h + PAD), CELL_W, cell_h)
        })
        .collect();
    Geo { w, h, cells }
}

fn draw_design(c: &mut image::RgbImage, d: Design, accent: image::Rgb<u8>, dark: bool, geo: &Geo) {
    let (w, h) = (c.width() as i32, c.height() as i32);
    match d {
        Design::Plain => {}
        Design::Dots => {
            let mut row = 0;
            let mut y = 20;
            while y < h {
                let off = if row % 2 == 0 { 20 } else { 0 };
                let mut x = off;
                while x < w {
                    fill_circle(c, x, y, 7, accent);
                    x += 40;
                }
                y += 40;
                row += 1;
            }
        }
        Design::Stripes => {
            let mut x = 0;
            let mut i = 0;
            while x < w {
                if i % 2 == 0 {
                    fill_rect(c, x, 0, 20, h as u32, accent);
                }
                x += 20;
                i += 1;
            }
        }
        Design::Checker => {
            let s = 30;
            let mut y = 0;
            let mut r = 0;
            while y < h {
                let mut x = 0;
                let mut cc = 0;
                while x < w {
                    if (r + cc) % 2 == 0 {
                        fill_rect(c, x, y, s as u32, s as u32, accent);
                    }
                    x += s;
                    cc += 1;
                }
                y += s;
                r += 1;
            }
        }
        Design::Film => {
            let hole = if dark { image::Rgb([235, 235, 235]) } else { image::Rgb([40, 40, 40]) };
            let (hw, hh) = (16u32, 26u32);
            let lx = ((PAD - hw) / 2) as i32;
            let rx = (geo.w - PAD + (PAD - hw) / 2) as i32;
            let mut y = 24;
            while y + (hh as i32) < h - 8 {
                fill_rect(c, lx, y, hw, hh, hole);
                fill_rect(c, rx, y, hw, hh, hole);
                y += 52;
            }
        }
    }
}

fn compose(
    shots: &[Shot],
    layout: Layout,
    frame: &FrameStyle,
    date_pos: DatePos,
    date: &str,
    stickers: &[image::RgbaImage],
) -> (image::RgbImage, Geo) {
    let aspect = shots[0].size[1] as f32 / shots[0].size[0] as f32;
    let geo = geometry(shots.len(), layout, aspect);
    let mut canvas = image::RgbImage::from_pixel(geo.w, geo.h, image::Rgb(frame.color));

    let lum = 0.299 * frame.color[0] as f32 + 0.587 * frame.color[1] as f32 + 0.114 * frame.color[2] as f32;
    let dark = lum < 128.0;
    let accent = shade(frame.color, if dark { 40 } else { -22 });
    draw_design(&mut canvas, frame.design, accent, dark, &geo);

    // photos
    for (s, &(x, y, w, h)) in shots.iter().zip(geo.cells.iter()) {
        if let Some(img) = image::RgbImage::from_raw(s.size[0] as u32, s.size[1] as u32, s.out.clone()) {
            let small = image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle);
            image::imageops::overlay(&mut canvas, &small, x as i64, y as i64);
        }
    }

    // date + brand
    let tc = if dark { image::Rgb([245, 245, 245]) } else { image::Rgb([40, 30, 25]) };
    let foot_top = (geo.h - FOOTER) as i32;
    let brand: u32 = 4;
    let bw = text_width("JE1", brand) as i32;
    let bx = (geo.w as i32 - bw) / 2;
    match date_pos {
        DatePos::Footer => {
            let scale: u32 = 5;
            let tw = text_width(date, scale) as i32;
            draw_text(&mut canvas, date, (geo.w as i32 - tw) / 2, foot_top + 30, scale, tc);
            draw_text(&mut canvas, "JE1", bx, foot_top + 81, brand, tc);
        }
        DatePos::OnPhoto => {
            if let Some(&(x, y, w, h)) = geo.cells.last() {
                let scale: u32 = 4;
                let tw = text_width(date, scale) as i32;
                let tx = (x + w) as i32 - tw - 18;
                let ty = (y + h) as i32 - 28 - 14;
                draw_text(&mut canvas, date, tx + 3, ty + 3, scale, image::Rgb([0, 0, 0]));
                draw_text(&mut canvas, date, tx, ty, scale, image::Rgb([255, 255, 255]));
            }
            draw_text(&mut canvas, "JE1", bx, foot_top + 61, brand, tc);
        }
        DatePos::Off => {
            draw_text(&mut canvas, "JE1", bx, foot_top + 61, brand, tc);
        }
    }

    // stickers (placeholders until PNGs are added to the "stickers" folder)
    if frame.stickers {
        let (w, h) = (geo.w as i32, geo.h as i32);
        let pad = PAD as i32;
        let r: i32 = 50;
        let slots = [
            (pad, pad + 20),
            (w - pad, (h as f32 * 0.30) as i32),
            (pad, (h as f32 * 0.62) as i32),
            (w - pad, h - FOOTER as i32 - 20),
        ];
        for (i, &(cx, cy)) in slots.iter().enumerate() {
            if stickers.is_empty() {
                // PLACEHOLDER sticker
                fill_diamond(&mut canvas, cx, cy, r, image::Rgb([255, 150, 180]));
                fill_diamond(&mut canvas, cx, cy, r - 12, image::Rgb([255, 255, 255]));
                fill_circle(&mut canvas, cx, cy, r / 4, image::Rgb([255, 150, 180]));
            } else {
                let st = &stickers[i % stickers.len()];
                let d = (r * 2) as u32;
                let small = image::imageops::resize(st, d, d, image::imageops::FilterType::Triangle);
                blend(&mut canvas, &small, cx - r, cy - r);
            }
        }
    }

    (canvas, geo)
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

fn soft_blob(painter: &egui::Painter, center: egui::Pos2, radius: f32, rgb: [u8; 3], alpha: u8) {
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(
        center,
        Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], alpha),
    );
    let n = 48usize;
    for i in 0..n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        mesh.colored_vertex(
            center + egui::vec2(a.cos() * radius, a.sin() * radius),
            Color32::TRANSPARENT,
        );
    }
    for i in 0..n {
        let a = 1 + i as u32;
        let b = 1 + ((i + 1) % n) as u32;
        mesh.add_triangle(0, a, b);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_background(painter: &egui::Painter, rect: egui::Rect) {
    let mut mesh = egui::epaint::Mesh::default();
    mesh.colored_vertex(rect.left_top(), Color32::from_rgb(253, 248, 241));
    mesh.colored_vertex(rect.right_top(), Color32::from_rgb(250, 238, 232));
    mesh.colored_vertex(rect.right_bottom(), Color32::from_rgb(246, 226, 216));
    mesh.colored_vertex(rect.left_bottom(), Color32::from_rgb(238, 232, 245));
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));

    let big = rect.width().max(rect.height());
    soft_blob(
        painter,
        rect.left_top() + egui::vec2(rect.width() * 0.15, rect.height() * 0.12),
        big * 0.45,
        [255, 205, 195],
        90,
    );
    soft_blob(
        painter,
        rect.right_bottom() - egui::vec2(rect.width() * 0.12, rect.height() * 0.15),
        big * 0.5,
        [205, 190, 240],
        80,
    );
}

fn draw_button(
    ui: &mut egui::Ui,
    text: &str,
    size: egui::Vec2,
    radius: f32,
    text_size: f32,
    filled: bool,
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
    draw_button(ui, text, egui::vec2(260.0, 64.0), 32.0, 24.0, true, true)
}

fn nav_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    draw_button(ui, text, egui::vec2(200.0, 60.0), 30.0, 22.0, true, true)
}

fn choice(ui: &mut egui::Ui, text: &str, selected: bool, size: egui::Vec2) -> egui::Response {
    draw_button(ui, text, size, 16.0, 24.0, selected, true)
}

fn small_choice(ui: &mut egui::Ui, text: &str, selected: bool, size: egui::Vec2) -> egui::Response {
    draw_button(ui, text, size, 12.0, 18.0, selected, true)
}

fn swatch(ui: &mut egui::Ui, c: [u8; 3], selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(44.0, 44.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15);
    let r = rect.shrink(4.0).expand(2.0 * t);
    let col = Color32::from_rgb(c[0], c[1], c[2]);
    let p = ui.painter();
    p.rect_filled(r, 18.0, col);
    p.rect_stroke(r, 18.0, egui::Stroke::new(1.5_f32, Color32::from_gray(170)));
    if selected {
        p.rect_stroke(r.expand(4.0), 22.0, egui::Stroke::new(3.0_f32, BROWN));
    }
    resp
}

fn thumb_card(
    ui: &mut egui::Ui,
    tex: &egui::TextureHandle,
    img: egui::Vec2,
    label: &str,
    selected: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(img.x, img.y + 24.0), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15);
    let ir = egui::Rect::from_min_size(rect.min, img);
    egui::Image::new(tex).rounding(6.0).paint_at(ui, ir);
    if selected {
        ui.painter()
            .rect_stroke(ir.expand(2.0), 8.0, egui::Stroke::new(3.0_f32, BROWN));
    } else if t > 0.0 {
        ui.painter().rect_stroke(
            ir.expand(2.0),
            8.0,
            egui::Stroke::new(2.0_f32, TAN.gamma_multiply(t)),
        );
    }
    ui.painter().text(
        egui::pos2(rect.center().x, rect.max.y - 10.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(14.0),
        BROWN,
    );
    resp
}

fn photo_card(ui: &mut egui::Ui, tex: &egui::TextureHandle, img_size: egui::Vec2, label: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(img_size.x, img_size.y + 30.0),
        egui::Sense::click(),
    );
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let t = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15);
    let img_rect = egui::Rect::from_min_size(rect.min, img_size);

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
    ui.horizontal_top(|ui| {
        ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
        add(ui);
    });
}

fn step_bar(ui: &mut egui::Ui, current: usize) {
    let steps = ["LAYOUT", "STYLE", "SHOOT", "PICK", "EDIT"];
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
    ui.add_space(8.0);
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
            Color32::from_gray(232)
        };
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
            geo: None,
            status: String::new(),
            selected: 0,
            thumbs: Vec::new(),
            thumbs_key: None,
            dirty: false,
            frame: FrameStyle { color: [255, 255, 255], design: Design::Plain, stickers: false },
            date_pos: DatePos::Footer,
            date_text: today(),
            stickers: load_stickers(),
        }
    }

    fn pull_frame(&mut self, ctx: &egui::Context) {
        let frame = self.latest.lock().unwrap().take();
        if let Some((size, mut px)) = frame {
            if MIRROR {
                mirror(size[0], &mut px);
            }
            let img = if self.filter == Filter::Original {
                egui::ColorImage::from_rgb(size, &px)
            } else {
                let mut f = px.clone();
                apply_filter(self.filter, &mut f);
                egui::ColorImage::from_rgb(size, &f)
            };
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
        self.selected = 0;
        self.date_text = today();
        self.thumbs_key = None;
        self.countdown_start = Instant::now();
        self.screen = Screen::Shoot;
    }

    fn capture(&mut self, ctx: &egui::Context) {
        if let Some((size, px)) = self.last_px.clone() {
            let shot = Shot::new(ctx, size, px, self.filter);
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
            self.thumbs_key = None;
            self.flash = Some(Instant::now());
        }
        self.countdown_start = Instant::now();
    }

    fn go_edit(&mut self) {
        if self.shots.is_empty() {
            return;
        }
        self.selected = 0;
        self.dirty = true;
        self.thumbs_key = None;
        self.screen = Screen::Edit;
    }

    fn recompose(&mut self, ctx: &egui::Context) {
        if self.shots.is_empty() {
            return;
        }
        let (img, geo) = compose(
            &self.shots,
            self.layout,
            &self.frame,
            self.date_pos,
            &self.date_text,
            &self.stickers,
        );
        let size = [img.width() as usize, img.height() as usize];
        let color = egui::ColorImage::from_rgb(size, img.as_raw());
        match &mut self.strip_tex {
            Some(t) => t.set(color, egui::TextureOptions::default()),
            None => {
                self.strip_tex = Some(ctx.load_texture("strip", color, egui::TextureOptions::default()))
            }
        }
        self.composed = Some(img);
        self.geo = Some(geo);
        self.dirty = false;
    }

    fn make_thumbs(&mut self, ctx: &egui::Context) {
        let Some(s) = self.shots.get(self.selected) else { return };
        let (w, h) = (s.size[0] as u32, s.size[1] as u32);
        let mut raw = s.raw.clone();
        if s.flip {
            mirror(s.size[0], &mut raw);
        }
        let Some(img) = image::RgbImage::from_raw(w, h, raw) else { return };
        let tw = 120u32;
        let th = (120.0 * h as f32 / w as f32) as u32;
        let small = image::imageops::resize(&img, tw, th, image::imageops::FilterType::Triangle);
        for (i, f) in Filter::ALL.iter().enumerate() {
            let mut px = small.as_raw().clone();
            apply_filter(*f, &mut px);
            let ci = egui::ColorImage::from_rgb([tw as usize, th as usize], &px);
            match self.thumbs.get_mut(i) {
                Some(t) => t.set(ci, egui::TextureOptions::default()),
                None => self
                    .thumbs
                    .push(ctx.load_texture("thumb", ci, egui::TextureOptions::default())),
            }
        }
        self.thumbs_key = Some((self.selected, s.flip));
    }

    // ----- screens -----

    fn welcome(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_size();
        let ph = (avail.y - 360.0).clamp(300.0, 720.0);
        let pw = (avail.x * 0.8).min(1100.0);
        ui.vertical_centered(|ui| {
            ui.add_space(6.0);
            ui.label(RichText::new("JE1").size(96.0).strong().color(BROWN));
            ui.label(RichText::new("PHOTO BOOTH").size(30.0).color(BROWN));
            ui.add_space(14.0);
            self.preview(ui, pw, ph);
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
        let avail = ui.available_size();
        let pmax_w = (avail.x - 410.0 - 70.0).clamp(300.0, 1200.0);
        let pmax_h = (avail.y - 230.0).clamp(250.0, 780.0);
        let base = self
            .live
            .as_ref()
            .map(|t| t.size_vec2())
            .unwrap_or(egui::vec2(640.0, 480.0));
        let psize = fit(base, pmax_w, pmax_h);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("CHOOSE YOUR STYLE!").size(40.0).color(BROWN));
            ui.add_space(16.0);
            center_row(ui, &[psize.x, 410.0], |ui| {
                self.preview(ui, pmax_w, pmax_h);
                ui.vertical(|ui| {
                    ui.add_space(6.0);
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                    for chunk in Filter::ALL.chunks(2) {
                        ui.horizontal(|ui| {
                            for f in chunk {
                                if small_choice(ui, f.name(), self.filter == *f, egui::vec2(200.0, 60.0))
                                    .clicked()
                                {
                                    self.filter = *f;
                                }
                            }
                        });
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
        let remaining = COUNTDOWN_SECS as i32 - (elapsed as i32);

        let avail = ui.available_size();
        let gap = ui.spacing().item_spacing.x;
        let aspect = self
            .live
            .as_ref()
            .map(|t| {
                let s = t.size_vec2();
                s.y / s.x
            })
            .unwrap_or(0.75);
        let tw = ((avail.x - gap * (total as f32 - 1.0)) / total as f32).min(260.0);
        let thumb = egui::vec2(tw, tw * aspect);
        let pmax_h = (avail.y - thumb.y - 110.0).max(240.0);
        let pmax_w = (avail.x * 0.96).min(1300.0);
        let widths = vec![thumb.x; total];

        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(format!("PHOTO {} / {}", target + 1, total))
                    .size(32.0)
                    .color(BROWN),
            );
            ui.add_space(8.0);
            if let Some(rect) = self.preview(ui, pmax_w, pmax_h) {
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
                for i in 0..total {
                    if let Some(s) = self.shots.get(i) {
                        let r = ui.add(egui::Image::new(&s.tex).fit_to_exact_size(thumb).rounding(8.0));
                        if i == target {
                            ui.painter().rect_stroke(
                                r.rect.expand(2.0),
                                10.0,
                                egui::Stroke::new(3.0_f32, BROWN),
                            );
                        }
                    } else {
                        let (rect, _) = ui.allocate_exact_size(thumb, egui::Sense::hover());
                        let stroke_col = if i == target { BROWN } else { TAN };
                        ui.painter().rect_filled(rect, 8.0, Color32::from_white_alpha(120));
                        ui.painter().rect_stroke(rect, 8.0, egui::Stroke::new(2.0_f32, stroke_col));
                        ui.painter().text(
                            rect.center(),
                            Align2::CENTER_CENTER,
                            format!("{}", i + 1),
                            FontId::proportional(thumb.y * 0.4),
                            stroke_col,
                        );
                    }
                }
            });
        });

        if elapsed >= COUNTDOWN_SECS {
            self.capture(ctx);
        }
        ctx.request_repaint_after(Duration::from_millis(33));
    }

    fn pick(&mut self, ui: &mut egui::Ui) {
        step_bar(ui, 3);
        let avail = ui.available_size();
        let n = self.shots.len().max(1);
        let (cols, max_card_w) = match self.layout {
            Layout::Strip2 => (2usize, 760.0_f32),
            Layout::Strip4 => (4usize, 520.0_f32),
            Layout::Grid6 => (3usize, 640.0_f32),
        };
        let rows = (n + cols - 1) / cols;
        let sx = 20.0_f32;
        ui.spacing_mut().item_spacing = egui::vec2(sx, 14.0);
        let max_w = ((avail.x - sx * (cols as f32 - 1.0)) / cols as f32).min(max_card_w);
        let max_h = ((avail.y - 175.0 - rows as f32 * 44.0) / rows as f32).max(120.0);
        let tsize = self
            .shots
            .first()
            .map(|s| fit(s.tex.size_vec2(), max_w, max_h))
            .unwrap_or(egui::vec2(max_w, max_h));

        let mut retake = None;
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
                    self.go_edit();
                }
            });
        });

        if let Some(i) = retake {
            self.retake = Some(i);
            self.countdown_start = Instant::now();
            self.screen = Screen::Shoot;
        }
    }

    fn edit_screen(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        step_bar(ui, 4);
        if self.shots.is_empty() {
            self.screen = Screen::Welcome;
            return;
        }
        if self.selected >= self.shots.len() {
            self.selected = 0;
        }
        if self.dirty {
            self.recompose(ctx);
        }
        if self.thumbs_key != Some((self.selected, self.shots[self.selected].flip)) {
            self.make_thumbs(ctx);
        }

        let selected = self.selected;
        let cur_filter = self.shots[selected].filter;
        let cur_flip = self.shots[selected].flip;
        let geo = self.geo.clone();
        let strip = self.strip_tex.clone();

        let avail = ui.available_size();
        let side = 420.0_f32;
        let gap = 30.0_f32;
        let sp = ui.spacing().item_spacing.x;
        let center_w = (avail.x - 2.0 * side - 2.0 * gap - 4.0 * sp - 4.0).max(280.0);
        let prev_h = (avail.y - 50.0).max(300.0);
        let prev_w = (center_w - 10.0).max(200.0);

        let mut set_filter: Option<Filter> = None;
        let mut apply_all = false;
        let mut flip = false;
        let mut pick: Option<usize> = None;
        let mut go_back = false;
        let mut go_next = false;

        ui.horizontal_top(|ui| {
            // ---- left: photo filters ----
            ui.allocate_ui_with_layout(
                egui::vec2(side, avail.y),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_width(side);
                    ui.label(
                        RichText::new(format!("EDITING PHOTO {}", selected + 1))
                            .size(26.0)
                            .color(BROWN),
                    );
                    ui.add_space(16.0);
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                    for (row, chunk) in Filter::ALL.chunks(3).enumerate() {
                        ui.horizontal(|ui| {
                            for (c, f) in chunk.iter().enumerate() {
                                let i = row * 3 + c;
                                if let Some(t) = self.thumbs.get(i) {
                                    if thumb_card(ui, t, egui::vec2(110.0, 83.0), f.name(), *f == cur_filter)
                                        .clicked()
                                    {
                                        set_filter = Some(*f);
                                    }
                                }
                            }
                        });
                    }
                    ui.add_space(20.0);
                    let flip_text = if cur_flip { "FLIP PHOTO: ON" } else { "FLIP PHOTO" };
                    if small_choice(ui, flip_text, cur_flip, egui::vec2(350.0, 52.0)).clicked() {
                        flip = true;
                    }
                    if small_choice(ui, "APPLY FILTER TO ALL", false, egui::vec2(350.0, 52.0)).clicked() {
                        apply_all = true;
                    }
                },
            );

            ui.add_space(gap);

            // ---- center: strip preview ----
            ui.allocate_ui_with_layout(
                egui::vec2(center_w, avail.y),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.set_min_width(center_w);
                    if let Some(t) = &strip {
                        let size = fit(t.size_vec2(), prev_w, prev_h);
                        let resp = ui.add(
                            egui::Image::new(t)
                                .fit_to_exact_size(size)
                                .rounding(6.0)
                                .sense(egui::Sense::click()),
                        );
                        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if let Some(g) = &geo {
                            let s = size.x / g.w as f32;
                            if resp.clicked() {
                                if let Some(p) = resp.interact_pointer_pos() {
                                    let ix = (p.x - resp.rect.min.x) / s;
                                    let iy = (p.y - resp.rect.min.y) / s;
                                    pick = g.cells.iter().position(|&(x, y, w, h)| {
                                        ix >= x as f32
                                            && ix <= (x + w) as f32
                                            && iy >= y as f32
                                            && iy <= (y + h) as f32
                                    });
                                }
                            }
                            if let Some(&(x, y, w, h)) = g.cells.get(selected) {
                                let r = egui::Rect::from_min_size(
                                    resp.rect.min + egui::vec2(x as f32 * s, y as f32 * s),
                                    egui::vec2(w as f32 * s, h as f32 * s),
                                );
                                ui.painter().rect_stroke(
                                    r.expand(2.0),
                                    2.0,
                                    egui::Stroke::new(3.0_f32, Color32::from_rgb(235, 140, 60)),
                                );
                            }
                        }
                    }
                    ui.add_space(6.0);
                    ui.label(RichText::new("TAP A PHOTO TO EDIT IT").size(16.0).color(BROWN));
                },
            );

            ui.add_space(gap);

            // ---- right: frame options ----
            ui.allocate_ui_with_layout(
                egui::vec2(side, avail.y),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_width(side);
                    ui.label(RichText::new("FRAME COLOUR").size(22.0).color(BROWN));
                    ui.add_space(12.0);
                    ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                    for chunk in FRAME_COLORS.chunks(5) {
                        ui.horizontal(|ui| {
                            for (_name, c) in chunk {
                                if swatch(ui, *c, self.frame.color == *c).clicked() {
                                    self.frame.color = *c;
                                    self.dirty = true;
                                }
                            }
                        });
                    }

                    ui.add_space(26.0);
                    ui.label(RichText::new("FRAME DESIGN").size(22.0).color(BROWN));
                    ui.add_space(12.0);
                    let designs = [
                        (Design::Plain, "PLAIN"),
                        (Design::Dots, "DOTS"),
                        (Design::Stripes, "STRIPES"),
                        (Design::Checker, "CHECKER"),
                        (Design::Film, "FILM"),
                    ];
                    for chunk in designs.chunks(3) {
                        ui.horizontal(|ui| {
                            for (d, name) in chunk {
                                if small_choice(ui, name, self.frame.design == *d, egui::vec2(130.0, 48.0))
                                    .clicked()
                                {
                                    self.frame.design = *d;
                                    self.dirty = true;
                                }
                            }
                        });
                    }

                    ui.add_space(26.0);
                    ui.label(RichText::new("STICKERS").size(22.0).color(BROWN));
                    ui.add_space(12.0);
                    let st_text = if self.frame.stickers { "STICKERS: ON" } else { "STICKERS: OFF" };
                    if small_choice(ui, st_text, self.frame.stickers, egui::vec2(410.0, 48.0)).clicked() {
                        self.frame.stickers = !self.frame.stickers;
                        self.dirty = true;
                    }
                    if self.stickers.is_empty() {
                        ui.label(
                            RichText::new("Placeholders. Add PNGs to the 'stickers' folder.")
                                .size(14.0)
                                .color(BROWN),
                        );
                    }

                    ui.add_space(26.0);
                    ui.label(RichText::new("DATE").size(22.0).color(BROWN));
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let opts = [
                            (DatePos::Footer, "FOOTER"),
                            (DatePos::OnPhoto, "ON PHOTO"),
                            (DatePos::Off, "OFF"),
                        ];
                        for (p, name) in opts {
                            if small_choice(ui, name, self.date_pos == p, egui::vec2(130.0, 48.0)).clicked() {
                                self.date_pos = p;
                                self.dirty = true;
                            }
                        }
                    });
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.date_text)
                            .font(FontId::proportional(22.0))
                            .desired_width(200.0)
                            .char_limit(12),
                    );
                    if r.changed() {
                        self.dirty = true;
                    }

                    ui.add_space(28.0);
                    ui.horizontal(|ui| {
                        if nav_button(ui, "BACK").clicked() {
                            go_back = true;
                        }
                        if nav_button(ui, "NEXT").clicked() {
                            go_next = true;
                        }
                    });
                },
            );
        });

        // ----- apply actions -----
        if let Some(f) = set_filter {
            self.shots[selected].filter = f;
            self.shots[selected].rebuild();
            self.dirty = true;
        }
        if flip {
            let s = &mut self.shots[selected];
            s.flip = !s.flip;
            s.rebuild();
            self.dirty = true;
        }
        if apply_all {
            let f = self.shots[selected].filter;
            for s in self.shots.iter_mut() {
                s.filter = f;
                s.rebuild();
            }
            self.dirty = true;
        }
        if let Some(i) = pick {
            self.selected = i;
        }
        if go_back {
            self.screen = Screen::Pick;
        }
        if go_next {
            if self.dirty {
                self.recompose(ctx);
            }
            self.status.clear();
            self.screen = Screen::Done;
        }
        if self.dirty {
            ctx.request_repaint();
        }
    }

    fn done(&mut self, ui: &mut egui::Ui) {
        step_bar(ui, 5);
        let avail = ui.available_size();
        let strip = self.strip_tex.clone();
        let size = strip
            .as_ref()
            .map(|t| fit(t.size_vec2(), 700.0, (avail.y - 120.0).max(300.0)))
            .unwrap_or(egui::vec2(300.0, 500.0));
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("YOUR PHOTOS ARE READY!").size(36.0).color(BROWN));
            ui.add_space(10.0);
        });
        center_row(ui, &[size.x, 40.0, 260.0], |ui| {
            if let Some(t) = &strip {
                ui.add(egui::Image::new(t).fit_to_exact_size(size).rounding(6.0));
            }
            ui.add_space(40.0);
            ui.vertical(|ui| {
                ui.add_space(40.0);
                if big_button(ui, "SAVE").clicked() {
                    self.status = match &self.composed {
                        Some(img) => match save_strip(img) {
                            Ok(p) => format!("Saved: {}", p),
                            Err(e) => format!("Save failed: {}", e),
                        },
                        None => "Nothing to save".to_string(),
                    };
                }
                ui.add_space(10.0);
                if big_button(ui, "EDIT AGAIN").clicked() {
                    self.screen = Screen::Edit;
                }
                ui.add_space(10.0);
                draw_button(ui, "PRINT (soon)", egui::vec2(260.0, 64.0), 32.0, 24.0, false, false);
                ui.add_space(10.0);
                if big_button(ui, "FINISH").clicked() {
                    self.screen = Screen::Welcome;
                }
                if !self.status.is_empty() {
                    ui.add_space(10.0);
                    ui.label(RichText::new(&self.status).size(16.0).color(BROWN));
                }
            });
        });
    }
}

impl eframe::App for JE1App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        self.pull_frame(ctx);

        // soft gradient background
        let bg = ctx.layer_painter(egui::LayerId::background());
        paint_background(&bg, ctx.screen_rect());

        egui::CentralPanel::default()
            .frame(egui::Frame::none().inner_margin(24.0))
            .show(ctx, |ui| match self.screen {
                Screen::Welcome => self.welcome(ui),
                Screen::Layout => self.layout_screen(ui),
                Screen::Style => self.style_screen(ui),
                Screen::Shoot => self.shoot(ui, ctx),
                Screen::Pick => self.pick(ui),
                Screen::Edit => self.edit_screen(ui, ctx),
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