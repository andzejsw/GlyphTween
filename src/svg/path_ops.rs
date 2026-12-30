//! Filled-path Boolean operations and stroke expansion.
use super::{Error, Icon, MAX_PATHS, Path, Style, geometry::MAX_COMMANDS, header, write_path};
use i_overlay::core::{fill_rule::FillRule, overlay_rule::OverlayRule};
use kurbo::{BezPath, Cap, Join, PathEl, Stroke};

mod polygons;
use polygons::{Contours, Grid};
#[cfg(test)]
mod tests;

fn fill_style(style: &Style) -> Style {
    let mut fill = style.clone();
    fill.retain(|name, _| !name.starts_with("stroke"));
    fill
}

fn width(style: &Style) -> f64 {
    if style.contains_key("stroke") {
        style.get("stroke-width").map_or(1., |s| s.parse().unwrap())
    } else {
        0.
    }
}

fn fill_rule(style: &Style) -> FillRule {
    if style.get("fill-rule").is_some_and(|s| s == "evenodd") {
        FillRule::EvenOdd
    } else {
        FillRule::NonZero
    }
}

pub(crate) fn boolean(svg: &str, operation: &str) -> Result<String, Error> {
    let rule = match operation {
        "union" => OverlayRule::Union,
        "subtract" => OverlayRule::Difference,
        "intersect" => OverlayRule::Intersect,
        "exclude" => OverlayRule::Xor,
        _ => {
            return Err(Error::invalid(
                "INVALID_OPERATION",
                "Choose union, subtract, intersect or exclude.",
            ));
        }
    };
    let icon = Icon::normalize(svg, None, false)?;
    if icon.paths.len() < 2 {
        return Err(Error::invalid(
            "BOOLEAN_OPERANDS",
            "Supply at least two filled paths or shapes in document order.",
        ));
    }
    let mut grid = Grid::new(icon.viewport)?;
    let mut style = fill_style(&icon.paths[0].style);
    style.remove("fill-rule");
    let mut result = Contours::new();
    let mut clips = Contours::new();
    for (i, path) in icon.paths.iter().enumerate() {
        let at = |e: Error| e.at_path(i + 1);
        if width(&path.style) > 0. || path.style.get("fill").is_some_and(|s| s == "none") {
            return Err(at(Error::unsupported(
                "BOOLEAN_PAINT",
                "Use filled shapes. Run outline first to convert strokes into filled paths.",
            )));
        }
        // Resolve winding per operand before combining them. Oppositely wound
        // objects must never cancel out in a union.
        let bez = grid.path(path).map_err(at)?;
        let operand = grid.resolve(&bez, fill_rule(&path.style)).map_err(at)?;
        if i == 0 {
            result = operand;
        } else if rule == OverlayRule::Intersect {
            result = grid
                .combine(&result, &operand, rule, FillRule::NonZero)
                .map_err(at)?;
        } else {
            clips.extend(operand);
        }
    }
    // Canonical outer rings have one orientation and holes the opposite.
    // Use one overlay for all cutters, avoiding repeated rounding and
    // quadratic growth on a sheet of many disjoint icons.
    if rule != OverlayRule::Intersect {
        let fill = if rule == OverlayRule::Xor {
            FillRule::EvenOdd
        } else {
            FillRule::NonZero
        };
        result = grid.combine(&result, &clips, rule, fill)?;
    }
    let mut output = Output::new(&icon);
    output.polygon(&grid, &result, &style)?;
    Ok(output.finish())
}

pub(crate) fn outline(svg: &str) -> Result<String, Error> {
    let icon = Icon::normalize(svg, None, false)?;
    let mut grid = Grid::new(icon.viewport)?;
    let mut output = Output::new(&icon);
    let mut found = false;
    for (i, path) in icon.paths.iter().enumerate() {
        found |= expand(path, &mut grid, &mut output).map_err(|e| e.at_path(i + 1))?;
    }
    if !found {
        return Err(Error::invalid(
            "NO_STROKES",
            "Supply a path with a stroke and positive stroke width.",
        ));
    }
    Ok(output.finish())
}

fn expand(path: &Path, grid: &mut Grid, output: &mut Output) -> Result<bool, Error> {
    let style = &path.style;
    let width = width(style);
    let has_fill = style.get("fill").is_none_or(|s| s != "none")
        && style.get("fill-opacity").is_none_or(|s| s != "0");
    let bez = if width > 0. {
        Some(grid.path(path)?)
    } else {
        None
    };
    // Lines and move-only contours have no implicit black area.
    if has_fill && bez.as_ref().is_none_or(may_fill) {
        if bez.is_some() && style.contains_key("opacity") {
            return Err(Error::unsupported(
                "OUTLINE_OPACITY",
                "Element opacity composites the fill and stroke together. Remove it or use a stroke-only path with fill=\"none\".",
            ));
        }
        output.push(
            &path.data.sample(&path.data, 0.),
            &fill_style(style),
            path.data.stats().0,
        )?;
    }
    let Some(bez) = bez else {
        return Ok(false);
    };
    let cap = match style.get("stroke-linecap").map(String::as_str) {
        Some("round") => Cap::Round,
        Some("square") => Cap::Square,
        _ => Cap::Butt,
    };
    let join = match style.get("stroke-linejoin").map(String::as_str) {
        Some("round") => Join::Round,
        Some("bevel") => Join::Bevel,
        _ => Join::Miter,
    };
    let miter = style
        .get("stroke-miterlimit")
        .map_or(4., |s| s.parse().unwrap());
    let pen = Stroke::new(grid.width(width)?)
        .with_caps(cap)
        .with_join(join)
        .with_miter_limit(miter);
    // A single compound paint avoids darkening a translucent crossing.
    let contours = grid.stroke(&bez, &pen)?;
    let mut paint = Style::new();
    paint.insert("fill", style["stroke"].clone());
    if let Some(alpha) = style.get("stroke-opacity") {
        paint.insert("fill-opacity", alpha.clone());
    }
    if let Some(alpha) = style.get("opacity") {
        paint.insert("opacity", alpha.clone());
    }
    output.polygon(grid, &contours, &paint)?;
    Ok(true)
}

fn may_fill(bez: &BezPath) -> bool {
    let mut line = false;
    for el in bez.iter() {
        match el {
            PathEl::MoveTo(_) => line = false,
            PathEl::LineTo(_) if !line => line = true,
            PathEl::ClosePath => (),
            _ => return true,
        }
    }
    false
}

struct Output {
    svg: String,
    paths: usize,
    commands: usize,
}

impl Output {
    fn new(icon: &Icon) -> Self {
        Self {
            svg: header(icon.viewport),
            paths: 0,
            commands: 0,
        }
    }

    fn push(&mut self, data: &str, style: &Style, count: usize) -> Result<(), Error> {
        self.paths += 1;
        self.commands += count;
        if self.paths > MAX_PATHS || self.commands > MAX_COMMANDS {
            return Err(polygons::limit());
        }
        write_path(&mut self.svg, data, style);
        self.svg.push_str("/>\n");
        Ok(())
    }

    fn polygon(&mut self, grid: &Grid, contours: &Contours, style: &Style) -> Result<(), Error> {
        if !contours.is_empty() {
            let count = contours.iter().map(|c| c.len() + 1).sum();
            self.push(&grid.data(contours)?, style, count)?;
        }
        Ok(())
    }

    fn finish(mut self) -> String {
        // Keep even the empty set a valid input to normalize and frame.
        if self.paths == 0 {
            self.svg.push_str("  <path d=\"M0 0 Z\" fill=\"none\"/>\n");
        }
        self.svg.push_str("</svg>\n");
        self.svg
    }
}
