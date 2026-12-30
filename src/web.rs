//! Sample the active duration once. The initial delay belongs to playback.
use crate::{Error, project::Animation};
use serde_json::{Value, json};
use std::fmt::Write;

mod archive;
#[cfg(test)]
mod tests;
use archive::Archive;

pub(crate) fn frame_count(animation: &Animation, fps: u32) -> Result<u32, Error> {
    if !(1..=120).contains(&fps) {
        return Err(Error::invalid(
            "INVALID_FPS",
            "Choose 1 to 120 frames per second.",
        ));
    }
    let ticks = u64::from(animation.timing().0) * u64::from(fps);
    let intervals = ticks.div_ceil(1000);
    if intervals > 1200 {
        return Err(Error::invalid(
            "FRAME_LIMIT",
            "Reduce the duration or frame rate to at most 1201 frames including the endpoint.",
        ));
    }
    Ok(intervals as u32 + 1)
}

pub(crate) fn at(animation: &Animation, fps: u32, index: u32) -> f64 {
    let ticks = f64::from(animation.timing().0) * f64::from(fps);
    (f64::from(index) * 1000. / ticks).min(1.)
}

pub(crate) fn bundle(
    animation: &Animation,
    format: &str,
    fps: Option<u32>,
) -> Result<Vec<u8>, Error> {
    let web = match format {
        "web" => true,
        "zip" => false,
        _ => return Err(Error::invalid("INVALID_FORMAT", "Choose web or zip.")),
    };
    let rates = fps.as_slice();
    let rates: &[u32] = if rates.is_empty() { &[30, 60] } else { rates };
    // Validate *all* rates before sampling a potentially expensive project.
    let plans = rates
        .iter()
        .map(|&rate| frame_count(animation, rate).map(|count| (rate, count)))
        .collect::<Result<Vec<_>, _>>()?;
    let (duration_ms, delay_ms, repeat) = animation.timing();
    let mut archive = Archive::default();
    let mut variants = Vec::new();
    let mut figures = String::new();
    let mut css = String::new();
    for (rate, count) in plans {
        let variant = if web {
            let sheet = sprite(&mut archive, animation, rate, count, &mut css)?;
            writeln!(
                figures,
                r#"    <figure>
      <div class="glyphtween-{rate}" role="img" aria-label="Animation at {rate} frames per second"></div>
      <figcaption>{rate} fps · {count} frames</figcaption>
    </figure>"#
            ).unwrap();
            sheet
        } else {
            let mut paths = Vec::new();
            for i in 0..count {
                let path = format!("{rate}fps/frame-{i:04}.svg");
                archive.add(&path, &animation.frame(at(animation, rate, i)))?;
                paths.push(path);
            }
            json!({"fps":rate, "frame_count":count, "frames":paths})
        };
        variants.push(variant);
    }
    if web {
        archive.add(
            "index.html",
            &include_str!("web/index.html").replace("<!-- figures -->", &figures),
        )?;
        archive.add("sprites.css", &css)?;
    }
    let manifest = json!({
        "version":1, "format":format, "duration_ms":duration_ms, "delay_ms":delay_ms,
        "loop":repeat, "variants":variants
    });
    archive.add("manifest.json", &manifest.to_string())?;
    Ok(archive.finish())
}

fn sprite(
    archive: &mut Archive,
    animation: &Animation,
    rate: u32,
    count: u32,
    css: &mut String,
) -> Result<Value, Error> {
    let columns = (count - 1).isqrt() + 1;
    let rows = count.div_ceil(columns);
    let (sheet, [_, _, w, h]) = crate::sprites::sheet(count, columns, archive.remaining(), |i| {
        animation.frame(at(animation, rate, i))
    })
    .map_err(|e| {
        if e.code == "SHEET_LIMIT" {
            archive::limit()
        } else {
            e
        }
    })?;
    let path = format!("{rate}fps/sheet.svg");
    archive.add(&path, &sheet)?;
    let (duration, delay, repeat) = animation.timing();
    let iterations = if repeat { "infinite" } else { "1" };
    let class = format!("glyphtween-{rate}");
    writeln!(
        css,
        r#".{class} {{
  display: block;
  width: min(100%, 12rem);
  aspect-ratio: {w} / {h};
  background: url("{path}") 0% 0% / {}% {}% no-repeat;
  animation: {class} {duration}ms step-end {delay}ms {iterations} both;
}}
@media (prefers-reduced-motion: reduce) {{
  .{class} {{ animation: none; }}
}}
@keyframes {class} {{"#,
        columns * 100,
        rows * 100,
    )
    .unwrap();
    // Background percentages apply to (viewport - image) on each axis.
    // Separate keyframes also handle row wraps and a short last interval.
    let position = |cell, cells: u32| 100. * f64::from(cell) / f64::from((cells - 1).max(1));
    for i in 0..count {
        let time = at(animation, rate, i) * 100.;
        let x = position(i % columns, columns);
        let y = position(i / columns, rows);
        writeln!(css, "  {time}% {{ background-position: {x}% {y}%; }}").unwrap();
    }
    css.push_str("}\n");
    Ok(json!({
        "fps":rate, "frame_count":count, "sheet":path, "class":class,
        "columns":columns, "rows":rows
    }))
}
