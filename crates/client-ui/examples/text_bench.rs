//! Headless-Mikrobenchmark für den CPU-schweren Teil des Text-Stacks
//! (cosmic-text-Shaping + swash-Rasterisierung) — ohne SDL, daher in einer
//! Agent-/CI-Umgebung lauffähig.
//!
//! Die einzigen Schritte, die hier NICHT gemessen werden, sind das Hochladen
//! ins Atlas-Texture und das GPU-`copy` — beides sind günstige Operationen.
//!
//! Ausführen: `cargo run -p modo-client-ui --example text_bench --release`

use std::time::Instant;

use cosmic_text::{Attrs, Buffer, FontSystem, Metrics, Shaping, SwashCache};

const FONT: f32 = 15.0;
const LINE_HEIGHT: f32 = FONT * 1.3;
const VISIBLE_ROWS: usize = 60; // eine Bildschirmseite
const TOTAL: usize = 10_000;

fn messages(n: usize) -> Vec<String> {
    let authors = ["anna", "björn", "chloé", "mehmet", "私", "dmitri"];
    let snippets = [
        "Kurzer Hinweis zum Deploy 🚀",
        "Hat jemand die Logs gesehen? Fehler bei der Authentifizierung.",
        "👍 sieht gut aus für mich",
        "Meeting verschieben? Ümläüte: ä ö ü ß",
        "fixed it 🎉 — off-by-one im Pagination-Cursor",
        "Lorem ipsum dolor sit amet, consetetur sadipscing elitr, sed diam.",
        "emoji parade: 😀 🐙 🔥 🌊 ✨ 🦀 💜",
    ];
    (0..n)
        .map(|i| {
            format!(
                "[{i:05}] {}: {}",
                authors[i % authors.len()],
                snippets[i % snippets.len()]
            )
        })
        .collect()
}

/// Shapet eine Zeile und rasterisiert alle ihre Glyphen (füllt swash-Cache).
fn shape_and_rasterize(fs: &mut FontSystem, swash: &mut SwashCache, text: &str) -> usize {
    let metrics = Metrics::new(FONT, LINE_HEIGHT);
    let mut buffer = Buffer::new(fs, metrics);
    buffer.set_size(fs, Some(900.0), None);
    buffer.set_text(fs, text, &Attrs::new(), Shaping::Advanced, None);
    buffer.shape_until_scroll(fs, false);

    let mut glyphs = 0usize;
    // layout_runs leiht `buffer`; cache_keys vorher einsammeln, dann rasterisieren.
    let mut keys = Vec::new();
    for run in buffer.layout_runs() {
        for g in run.glyphs.iter() {
            keys.push(g.physical((0.0, 0.0), 1.0).cache_key);
            glyphs += 1;
        }
    }
    for key in keys {
        let _ = swash.get_image(fs, key);
    }
    glyphs
}

fn main() {
    let mut fs = FontSystem::new();
    let mut swash = SwashCache::new();
    let msgs = messages(TOTAL);

    // 1) Kalter Worst-Case-Frame: 60 frische Zeilen shapen + rasterisieren.
    let t = Instant::now();
    let mut glyphs = 0;
    for m in msgs.iter().take(VISIBLE_ROWS) {
        glyphs += shape_and_rasterize(&mut fs, &mut swash, m);
    }
    let cold = t.elapsed();

    // 2) Warmer Frame: dieselben 60 Zeilen erneut (swash-Cache greift).
    let t = Instant::now();
    for m in msgs.iter().take(VISIBLE_ROWS) {
        shape_and_rasterize(&mut fs, &mut swash, m);
    }
    let warm = t.elapsed();

    // 3) Alle 10k Zeilen einmal vollständig shapen + rasterisieren.
    let t = Instant::now();
    for m in msgs.iter() {
        shape_and_rasterize(&mut fs, &mut swash, m);
    }
    let all = t.elapsed();

    println!("--- modo Text-Stack Benchmark ---");
    println!("Glyphen in 60 sichtbaren Zeilen: {glyphs}");
    println!(
        "Kalter Frame (60 Zeilen, frisch shapen+rastern): {:.2} ms",
        cold.as_secs_f64() * 1000.0
    );
    println!(
        "Warmer Frame (60 Zeilen, swash-Cache):           {:.2} ms",
        warm.as_secs_f64() * 1000.0
    );
    println!(
        "Alle {TOTAL} Zeilen einmal:                      {:.2} ms ({:.1} us/Zeile)",
        all.as_secs_f64() * 1000.0,
        all.as_secs_f64() * 1_000_000.0 / TOTAL as f64
    );
    println!();
    println!("Frame-Budget bei 60 fps = 16.67 ms. Im echten Client werden pro");
    println!("Frame nur sichtbare Zeilen geshaped (mit zusätzlichem Shaping-Cache),");
    println!("die Rasterisierung erfolgt einmalig pro Glyph.");
}
