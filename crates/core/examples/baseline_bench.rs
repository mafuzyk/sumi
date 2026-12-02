//! Reproducible performance baseline for Sumi (0.1.4+).
//!
//! Run with:
//! `cargo run --release -p sumi-core --example baseline_bench`

use std::sync::Arc;
use std::time::{Duration, Instant};

use sumi_core::{CanvasSession, PenSample, PointerKind};
use sumi_engine::document::{BlendMode, Document};
use sumi_engine::geom::Vec2;
use sumi_engine::stroke::Stamp;
use sumi_gpu::{Canvas, Gpu, StrokeStyle, StrokeTool};

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = (((sorted.len() - 1) as f64) * p).round() as usize;
    sorted.get(idx).copied().unwrap_or(0.0)
}

fn summarize_ms(samples: &mut [f64]) -> (f64, f64, f64) {
    samples.sort_by(|a, b| a.total_cmp(b));
    let med = percentile(samples, 0.50);
    let p95 = percentile(samples, 0.95);
    let max = samples.last().copied().unwrap_or(0.0);
    (med, p95, max)
}

fn allocator_mb(gpu: &Gpu) -> (f64, f64) {
    gpu.flush();
    match gpu.device.generate_allocator_report() {
        Some(r) => (r.total_allocated_bytes as f64 / 1_048_576.0, r.total_reserved_bytes as f64 / 1_048_576.0),
        None => (0.0, 0.0),
    }
}

fn bench_gpu_canvas(gpu: &Gpu, side: u32, layer_count: usize, frames: usize) {
    let mut doc = Document::new(side, side);
    let t0 = Instant::now();
    let Ok(mut canvas) = Canvas::new(gpu, &doc) else {
        println!("  [GPU {side}x{side}] Canvas::new failed");
        return;
    };
    canvas.render(gpu, &mut doc, None);
    gpu.flush();
    let create_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let modes = [BlendMode::Normal, BlendMode::Multiply, BlendMode::Screen, BlendMode::Overlay];
    let mut layer_ids = vec![doc.current()];
    for i in 1..layer_count {
        let id = doc.add_layer();
        doc.set_blend(id, modes.get(i % modes.len()).copied().unwrap_or(BlendMode::Normal));
        doc.set_opacity(id, 0.85);
        layer_ids.push(id);
    }

    // Paint one diagonal stroke onto each layer so every layer has non-empty pixels.
    let style = StrokeStyle::new(StrokeTool::Paint, [0.2, 0.45, 0.75], 0.8);
    let mut stroke_times = Vec::with_capacity(24);
    for (idx, &id) in layer_ids.iter().enumerate() {
        let start_y = ((idx as f32 + 1.0) / (layer_count as f32 + 1.0)) * side as f32;
        let stamps: Vec<Stamp> = (0..64)
            .map(|k| {
                let t = k as f32 / 63.0;
                Stamp::round(Vec2::new(t * side as f32, start_y), (side as f32 * 0.012).max(4.0), 0.75)
            })
            .collect();
        let s0 = Instant::now();
        canvas.begin_stroke(id, style);
        canvas.add_stamps(&stamps);
        canvas.end_stroke();
        canvas.render(gpu, &mut doc, None);
        gpu.flush();
        stroke_times.push(s0.elapsed().as_secs_f64() * 1000.0);
    }

    // Measure full invalidated composition frames (worst-case composite cost).
    let mut comp_times = Vec::with_capacity(frames);
    for _ in 0..frames {
        let c0 = Instant::now();
        canvas.invalidate();
        canvas.render(gpu, &mut doc, None);
        gpu.flush();
        comp_times.push(c0.elapsed().as_secs_f64() * 1000.0);
    }

    // Measure cached composition (active top layer edited with composite caching enabled).
    canvas.set_cache_composites(true);
    canvas.invalidate();
    canvas.render(gpu, &mut doc, None);
    while canvas.busy() {
        canvas.render(gpu, &mut doc, None);
    }
    gpu.flush();
    let top = *layer_ids.last().unwrap_or(&doc.current());
    let mut cached_stroke_times = Vec::with_capacity(frames);
    for i in 0..frames {
        let y = ((i % 16) as f32 + 1.0) * (side as f32 / 18.0);
        let stamps: Vec<Stamp> =
            (0..16).map(|k| Stamp::round(Vec2::new(k as f32 * (side as f32 / 20.0), y), 8.0, 0.8)).collect();
        let c0 = Instant::now();
        canvas.begin_stroke(top, style);
        canvas.add_stamps(&stamps);
        canvas.end_stroke();
        canvas.render(gpu, &mut doc, None);
        gpu.flush();
        cached_stroke_times.push(c0.elapsed().as_secs_f64() * 1000.0);
    }

    let (s_med, s_p95, _) = summarize_ms(&mut stroke_times);
    let (c_med, c_p95, c_max) = summarize_ms(&mut comp_times);
    let (cs_med, cs_p95, _) = summarize_ms(&mut cached_stroke_times);
    let tex_mb = canvas.texture_bytes() as f64 / 1_048_576.0;
    let (alloc_mb, res_mb) = allocator_mb(gpu);
    println!(
        "GPU {side}x{side} ({layer_count} layers): create={create_ms:.2}ms | stroke64 med={s_med:.2}ms p95={s_p95:.2}ms | full_comp med={c_med:.2}ms p95={c_p95:.2}ms max={c_max:.2}ms | cached_stroke16 med={cs_med:.2}ms p95={cs_p95:.2}ms | tex={tex_mb:.1}MiB gpu_alloc={alloc_mb:.1}MiB gpu_res={res_mb:.1}MiB | errors={}",
        gpu.errors()
    );
}

fn bench_adjustments_and_filters(gpu: &Gpu, side: u32) {
    let mut doc = Document::new(side, side);
    let paint_id = doc.add_layer();
    let _mask_id = doc.add_mask(paint_id);
    let _ = doc.add_layer();
    let _ = doc.add_adjustment_layer(
        Some("HSB".to_owned()),
        sumi_engine::document::AdjustmentSpec::Hsb { hue: 0.15, saturation: 1.15, brightness: 0.04 },
    );
    let _ = doc.add_adjustment_layer(
        Some("Levels".to_owned()),
        sumi_engine::document::AdjustmentSpec::Levels {
            in_black: 0.04,
            in_white: 0.96,
            gamma: 1.08,
            out_black: 0.0,
            out_white: 1.0,
        },
    );
    let _ = doc.add_adjustment_layer(
        Some("B/C".to_owned()),
        sumi_engine::document::AdjustmentSpec::BrightnessContrast { brightness: 0.05, contrast: 0.12 },
    );
    let Ok(mut canvas) = Canvas::new(gpu, &doc) else {
        println!("ADJ/FILTER {side}x{side}: Canvas::new failed");
        return;
    };

    let t_cold = Instant::now();
    canvas.render(gpu, &mut doc, None);
    gpu.flush();
    let cold_ms = t_cold.elapsed().as_secs_f64() * 1000.0;

    let mut warm_ms = Vec::with_capacity(15);
    for _ in 0..15 {
        let t0 = Instant::now();
        canvas.render(gpu, &mut doc, None);
        gpu.flush();
        warm_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let (warm_med, warm_p95, _) = summarize_ms(&mut warm_ms);

    let filters: [(&str, sumi_gpu::Filter); 6] = [
        ("BrightnessContrast", sumi_gpu::Filter::BrightnessContrast { brightness: 0.12, contrast: 0.2 }),
        (
            "Levels",
            sumi_gpu::Filter::Levels { in_black: 0.05, in_white: 0.95, gamma: 1.15, out_black: 0.0, out_white: 1.0 },
        ),
        ("Grayscale", sumi_gpu::Filter::Grayscale { weights: [0.299, 0.587, 0.114], amount: 1.0 }),
        (
            "DropShadow",
            sumi_gpu::Filter::DropShadow {
                offset: [8.0, 10.0],
                sigma: 10.0,
                opacity: 0.65,
                color: [0.0, 0.0, 0.0],
                glow: false,
            },
        ),
        ("Mosaic", sumi_gpu::Filter::Mosaic { cell_size: 16.0 }),
        (
            "FocusLines",
            sumi_gpu::Filter::FocusLines {
                centre: [side as f32 * 0.5, side as f32 * 0.5],
                density: 48.0,
                inner_radius: side as f32 * 0.2,
                thickness: 2.0,
                opacity: 0.8,
                color: [0.08, 0.08, 0.1],
                seed: 1.0,
                radial: true,
            },
        ),
    ];

    let mut filter_summary = Vec::with_capacity(filters.len());
    for (name, filter) in filters {
        let mut samples = Vec::with_capacity(5);
        for _ in 0..5 {
            let t0 = Instant::now();
            canvas.begin_transform(paint_id);
            canvas.set_filter(filter);
            canvas.render(gpu, &mut doc, None);
            gpu.flush();
            canvas.end_transform(false);
            samples.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        let (med, _, _) = summarize_ms(&mut samples);
        filter_summary.push(format!("{name}={med:.2}ms"));
    }

    let (alloc_mb, res_mb) = allocator_mb(gpu);
    println!(
        "ADJ {side}x{side} (3 adj + mask): cold={cold_ms:.2}ms | cached med={warm_med:.2}ms p95={warm_p95:.2}ms | alloc={alloc_mb:.1}/{res_mb:.1}MiB | FILTERS: {}",
        filter_summary.join(", ")
    );
}

fn bench_extended_session(side: u32) {
    let session = CanvasSession::new(side, side);
    if !session.prepare_offscreen() {
        println!("EXTENDED {side}x{side}: skipped (no offscreen GPU)");
        return;
    }
    session.resize_window(side.min(1024), side.min(1024));
    session.fit_view();
    session.set_brush_size(0.32);
    session.set_color(0.2, 0.35, 0.6);

    let mut stroke_ms = Vec::with_capacity(50);
    for s_idx in 0..50 {
        let y = 24.0 + ((s_idx % 12) as f32) * (side.min(1024) as f32 / 14.0);
        let mk = |k: usize| PenSample {
            x: 24.0 + k as f32 * 14.0,
            y,
            pressure: 0.35 + 0.55 * (k as f32 / 23.0),
            tilt: 0.15,
            orientation: 0.4,
            time_ms: (s_idx * 350 + k * 8) as f64,
            roll: 0.0,
        };
        let t0 = Instant::now();
        session.stroke_begin(PointerKind::Stylus, vec![mk(0)]);
        session.stroke_add((1..23).map(mk).collect());
        session.stroke_end(vec![mk(23)]);
        stroke_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let (st_med, st_p95, _) = summarize_ms(&mut stroke_ms);

    let mut undo_ms = Vec::with_capacity(10);
    for _ in 0..10 {
        let t0 = Instant::now();
        let _ = session.undo();
        undo_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let (undo_med, _, _) = summarize_ms(&mut undo_ms);

    let mut redo_ms = Vec::with_capacity(10);
    for _ in 0..10 {
        let t0 = Instant::now();
        let _ = session.redo();
        redo_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let (redo_med, _, _) = summarize_ms(&mut redo_ms);

    let t_trim = Instant::now();
    session.trim_memory();
    let trim_ms = t_trim.elapsed().as_secs_f64() * 1000.0;

    println!(
        "EXTENDED {side}x{side} (50 strokes + 10 undo/redo + trim): stroke med={st_med:.2}ms p95={st_p95:.2}ms | undo med={undo_med:.2}ms | redo med={redo_med:.2}ms | trim={trim_ms:.2}ms"
    );
}

fn bench_session_io(side: u32) {
    let session = CanvasSession::new(side, side);
    if !session.prepare_offscreen() {
        println!("IO {side}x{side}: skipped (no offscreen GPU)");
        return;
    }
    session.resize_window(side.min(1024), side.min(1024));
    session.fit_view();
    session.set_brush_size(0.35);
    session.set_color(0.15, 0.25, 0.55);

    // Measure end-to-end session stroke pipeline (engine interpolation + GPU submit).
    let mut stroke_ms = Vec::with_capacity(30);
    for s_idx in 0..30 {
        let y = 20.0 + ((s_idx % 10) as f32) * (side.min(1024) as f32 / 12.0);
        let mk = |k: usize| PenSample {
            x: 20.0 + k as f32 * 16.0,
            y,
            pressure: 0.4 + 0.5 * (k as f32 / 31.0),
            tilt: 0.2,
            orientation: 0.5,
            time_ms: (s_idx * 400 + k * 8) as f64,
            roll: 0.0,
        };
        let t0 = Instant::now();
        session.stroke_begin(PointerKind::Stylus, vec![mk(0)]);
        session.stroke_add((1..31).map(mk).collect());
        session.stroke_end(vec![mk(31)]);
        stroke_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let (st_med, st_p95, _) = summarize_ms(&mut stroke_ms);

    let root = std::env::temp_dir().join(format!("sumi-bench-{}-{side}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let art_dir = root.join("artwork");
    let pkg_path = root.join("artwork.sumi");
    let png_path = root.join("artwork.png");
    let _ = std::fs::create_dir_all(&art_dir);

    let t_save = Instant::now();
    let save_ok = session.save(art_dir.to_string_lossy().into_owned()).is_ok();
    let save_ms = t_save.elapsed().as_secs_f64() * 1000.0;

    let t_open = Instant::now();
    let open_ok = CanvasSession::open(art_dir.to_string_lossy().into_owned()).is_ok();
    let open_ms = t_open.elapsed().as_secs_f64() * 1000.0;

    let t_pkg = Instant::now();
    let pkg_ok = session.export_package(pkg_path.to_string_lossy().into_owned(), 1, None).is_ok();
    let pkg_ms = t_pkg.elapsed().as_secs_f64() * 1000.0;
    let pkg_kb = std::fs::metadata(&pkg_path).map(|m| m.len() as f64 / 1024.0).unwrap_or(0.0);

    let t_png = Instant::now();
    let png_ok = session.export_png(png_path.to_string_lossy().into_owned()).is_ok();
    let png_ms = t_png.elapsed().as_secs_f64() * 1000.0;
    let png_kb = std::fs::metadata(&png_path).map(|m| m.len() as f64 / 1024.0).unwrap_or(0.0);

    let _ = std::fs::remove_dir_all(&root);
    println!(
        "SESSION+IO {side}x{side}: stroke32 med={st_med:.2}ms p95={st_p95:.2}ms | save({save_ok})={save_ms:.1}ms | open({open_ok})={open_ms:.1}ms | export_sumi({pkg_ok})={pkg_ms:.1}ms ({pkg_kb:.1}KiB) | export_png({png_ok})={png_ms:.1}ms ({png_kb:.1}KiB)"
    );
    drop(Arc::clone(&session));
}

fn main() {
    let Ok(gpu) = Gpu::headless() else {
        eprintln!("No headless GPU available.");
        return;
    };
    let info = gpu.adapter.get_info();
    let limits = gpu.device.limits();
    println!(
        "ADAPTER: {} | backend={:?} | driver={} ({}) | max_tex_2d={} | max_buf={}MiB",
        info.name,
        info.backend,
        info.driver,
        info.driver_info,
        limits.max_texture_dimension_2d,
        limits.max_buffer_size >> 20
    );

    // Warm up pipelines outside timed sections.
    let warmup_doc = Document::new(64, 64);
    if let Ok(mut c) = Canvas::new(&gpu, &warmup_doc) {
        let mut d = warmup_doc;
        c.render(&gpu, &mut d, None);
        gpu.flush();
    }

    for &(side, layers, frames) in &[(1024, 10, 30), (2048, 10, 30), (4096, 10, 20), (8192, 2, 10)] {
        if side <= limits.max_texture_dimension_2d {
            bench_gpu_canvas(&gpu, side, layers, frames);
        }
    }
    for side in [1024, 2048, 4096] {
        bench_session_io(side);
    }
    if 2048 <= limits.max_texture_dimension_2d {
        bench_adjustments_and_filters(&gpu, 2048);
    }
    bench_extended_session(2048);
    let _ = Duration::from_millis(0);
}
