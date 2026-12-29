//! Convert basic SVG shapes to path data before the shared path parser runs.

use super::{geometry::MAX_COMMANDS, number, valid_number};
use crate::Error;
use roxmltree::Node;
use svgtypes::{Length, LengthUnit, NumberListParser};

pub(super) fn is_geometry_attribute(tag: &str, name: &str) -> bool {
    matches!(
        (tag, name),
        ("path", "d")
            | ("circle", "cx" | "cy" | "r")
            | ("ellipse", "cx" | "cy" | "rx" | "ry")
            | ("rect", "x" | "y" | "width" | "height" | "rx" | "ry")
            | ("line", "x1" | "y1" | "x2" | "y2")
            | ("polygon" | "polyline", "points")
    )
}

pub(super) fn path_data(node: Node<'_, '_>) -> Result<String, Error> {
    match node.tag_name().name() {
        "path" => node
            .attribute("d")
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .ok_or_else(|| {
                Error::invalid(
                    "INVALID_PATH",
                    "Provide path data in the d attribute of <path>.",
                )
                .at_command(1)
            }),
        "circle" | "ellipse" => ellipse(node),
        "rect" => rect(node),
        "polygon" | "polyline" => points(node),
        "line" => {
            let mut d = String::new();
            // Coincident endpoints can produce a visible dot with round caps.
            command(&mut d, 'M', &[length(node, "x1")?, length(node, "y1")?])?;
            command(&mut d, 'L', &[length(node, "x2")?, length(node, "y2")?])?;
            Ok(d)
        }
        tag => Err(Error::unsupported(
            "UNSUPPORTED_ELEMENT",
            format!("Convert <{tag}> to paths or basic SVG shapes."),
        )),
    }
}

// Coordinates default to zero. Sizes and radii have additional checks below.
pub(super) fn length(node: Node<'_, '_>, name: &str) -> Result<f64, Error> {
    let Some(value) = node.attribute(name) else {
        return Ok(0.0);
    };
    let tag = node.tag_name().name();
    let invalid = || {
        Error::invalid(
            "INVALID_LENGTH",
            format!("Use a finite {name} on <{tag}> between -1e12 and 1e12."),
        )
    };
    let len = value.trim().parse::<Length>().map_err(|_| invalid())?;
    if !valid_number(len.number) {
        return Err(invalid());
    }
    if !matches!(len.unit, LengthUnit::None | LengthUnit::Px) {
        return Err(Error::unsupported(
            "UNSUPPORTED_UNIT",
            format!("Convert {name} on <{tag}> to a unitless length or px."),
        ));
    }
    Ok(len.number)
}

fn size(node: Node<'_, '_>, name: &str) -> Result<f64, Error> {
    let n = length(node, name)?;
    if n <= 0.0 {
        let tag = node.tag_name().name();
        return Err(Error::invalid(
            "INVALID_SIZE",
            format!("Provide a positive {name} on <{tag}>."),
        ));
    }
    Ok(n)
}

fn radii(node: Node<'_, '_>) -> Result<(f64, f64), Error> {
    let rx = length(node, "rx")?;
    let ry = length(node, "ry")?;
    if rx < 0.0 || ry < 0.0 {
        let tag = node.tag_name().name();
        return Err(Error::invalid(
            "INVALID_SIZE",
            format!("Use nonnegative rx and ry on <{tag}>."),
        ));
    }
    // Resolve omitted radii before clamping. Explicit zero is significant.
    Ok(match (node.has_attribute("rx"), node.has_attribute("ry")) {
        (true, false) => (rx, rx),
        (false, true) => (ry, ry),
        _ => (rx, ry),
    })
}

fn ellipse(node: Node<'_, '_>) -> Result<String, Error> {
    let cx = length(node, "cx")?;
    let cy = length(node, "cy")?;
    let (rx, ry) = if node.has_tag_name("circle") {
        let r = size(node, "r")?;
        (r, r)
    } else {
        radii(node)?
    };
    if rx == 0.0 || ry == 0.0 {
        return Err(Error::invalid(
            "INVALID_SIZE",
            "Provide a positive rx or ry on <ellipse>. Both must be positive if specified.",
        ));
    }
    let mut d = String::new();
    command(&mut d, 'M', &[cx + rx, cy])?;
    for (x, y) in [(cx, cy + ry), (cx - rx, cy), (cx, cy - ry), (cx + rx, cy)] {
        command(&mut d, 'A', &[rx, ry, 0.0, 0.0, 1.0, x, y])?;
    }
    d.push_str(" Z");
    Ok(d)
}

fn rect(node: Node<'_, '_>) -> Result<String, Error> {
    let x = length(node, "x")?;
    let y = length(node, "y")?;
    let width = size(node, "width")?;
    let height = size(node, "height")?;
    let right = x + width;
    let bottom = y + height;
    let (rx, ry) = radii(node)?;
    let rx = rx.min(width / 2.0);
    let ry = ry.min(height / 2.0);
    let mut d = String::new();
    if rx == 0.0 || ry == 0.0 {
        command(&mut d, 'M', &[x, y])?;
        command(&mut d, 'L', &[right, y])?;
        command(&mut d, 'L', &[right, bottom])?;
        command(&mut d, 'L', &[x, bottom])?;
    } else {
        command(&mut d, 'M', &[x + rx, y])?;
        for (edge, [u, v]) in [
            ([right - rx, y], [right, y + ry]),
            ([right, bottom - ry], [right - rx, bottom]),
            ([x + rx, bottom], [x, bottom - ry]),
            ([x, y + ry], [x + rx, y]),
        ] {
            command(&mut d, 'L', &edge)?;
            command(&mut d, 'A', &[rx, ry, 0.0, 0.0, 1.0, u, v])?;
        }
    }
    d.push_str(" Z");
    Ok(d)
}

fn points(node: Node<'_, '_>) -> Result<String, Error> {
    let tag = node.tag_name().name();
    let closed = tag == "polygon";
    let minimum = if closed { 3 } else { 2 };
    let invalid = || {
        Error::invalid(
            "INVALID_POINTS",
            format!(
                "Provide at least {minimum} complete x,y pairs of unitless numbers in points on <{tag}>."
            ),
        )
    };
    let raw = node.attribute("points").ok_or_else(invalid)?.trim();
    if raw.ends_with(',') {
        return Err(invalid());
    }
    // PointsParser silently drops malformed tails and unpaired coordinates.
    let mut values = NumberListParser::from(raw);
    let mut count = 0;
    let mut d = String::new();
    while let Some(x) = values.next() {
        let x = x.map_err(|_| invalid())?;
        let y = values.next().ok_or_else(invalid)?.map_err(|_| invalid())?;
        // A polygon also needs a closing command.
        if count + usize::from(closed) == MAX_COMMANDS {
            return Err(Error::unsupported(
                "TOO_MANY_COMMANDS",
                format!("Simplify the SVG to at most {MAX_COMMANDS} normalized commands."),
            )
            .at_command(MAX_COMMANDS + 1));
        }
        command(&mut d, if count == 0 { 'M' } else { 'L' }, &[x, y])?;
        count += 1;
    }
    if count < minimum {
        return Err(invalid());
    }
    if closed {
        d.push_str(" Z");
    }
    Ok(d)
}

fn command(out: &mut String, op: char, args: &[f64]) -> Result<(), Error> {
    if !out.is_empty() {
        out.push(' ');
    }
    out.push(op);
    for (i, &v) in args.iter().enumerate() {
        // Sums like x + width can exceed the limit even for valid lengths.
        if !valid_number(v) {
            return Err(Error::invalid(
                "INVALID_COORDINATE",
                "Use shapes with finite coordinates between -1e12 and 1e12.",
            ));
        }
        if i != 0 {
            out.push(' ');
        }
        number(out, v);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(xml: &str) -> Result<String, Error> {
        path_data(roxmltree::Document::parse(xml).unwrap().root_element())
    }

    #[test]
    fn only_geometry_attributes_on_the_right_element_are_recognized() {
        assert!(is_geometry_attribute("path", "d"));
        assert!(is_geometry_attribute("ellipse", "ry"));
        assert!(!is_geometry_attribute("circle", "ry"));
        assert!(!is_geometry_attribute("g", "d"));
        assert!(!is_geometry_attribute("rect", "fill"));
        assert_eq!(convert("<path d='m1,2 h3'/>").unwrap(), "m1,2 h3");
        assert_eq!(convert("<path/>").unwrap_err().code, "INVALID_PATH");
        assert_eq!(convert("<use/>").unwrap_err().code, "UNSUPPORTED_ELEMENT");
    }

    #[test]
    fn circles_and_ellipses_use_clockwise_quarter_arcs() {
        let circle = convert("<circle cx='-1px' r='2'/>").unwrap();
        assert_eq!(circle, convert("<ellipse cx='-1' ry='2px'/>").unwrap());
        assert_eq!(circle, convert("<ellipse cx='-1' rx='2'/>").unwrap());
        assert_eq!(
            convert("<ellipse cx='4' cy='6' rx='2' ry='3'/>").unwrap(),
            "M6 6 A2 3 0 0 1 4 9 A2 3 0 0 1 2 6 A2 3 0 0 1 4 3 A2 3 0 0 1 6 6 Z"
        );
    }

    #[test]
    fn rectangles_resolve_missing_radii_before_clamping_each_axis() {
        let rect = |r| convert(&format!("<rect x='1' y='2' width='8' height='4' {r}/>")).unwrap();
        assert_eq!(rect(""), "M1 2 L9 2 L9 6 L1 6 Z");
        assert_eq!(rect("rx='3' ry='0'"), rect(""));
        assert_eq!(rect("rx='3'"), rect("ry='3'"));
        assert_eq!(rect("rx='30'"), rect("rx='4' ry='2'"));
        assert_eq!(
            rect("ry='3'"),
            "M4 2 L6 2 A3 2 0 0 1 9 4 L9 4 A3 2 0 0 1 6 6 L4 6 A3 2 0 0 1 1 4 L1 4 A3 2 0 0 1 4 2 Z"
        );
    }

    #[test]
    fn lines_and_point_lists_preserve_vertices_and_closure() {
        assert_eq!(
            convert("<line x2='1e1px' y1='-2'/>").unwrap(),
            "M0 -2 L10 0"
        );
        assert_eq!(convert("<line/>").unwrap(), "M0 0 L0 0");
        assert_eq!(
            convert("<polyline points='1,2 1,2'/>").unwrap(),
            "M1 2 L1 2"
        );
        assert_eq!(
            convert("<polygon points=' .5,1 2 -3, 0,1e1 '/>").unwrap(),
            "M0.5 1 L2 -3 L0 10 Z"
        );
    }

    #[test]
    fn malformed_point_lists_never_return_partial_paths() {
        for raw in [
            "",
            "0 1",
            "0,1 2,3 4",
            "0 1 2 3,",
            "0 1 2 3 bad",
            "0,,1 2 3",
        ] {
            let err = convert(&format!("<polyline points='{raw}'/>")).unwrap_err();
            assert_eq!(err.code, "INVALID_POINTS", "{raw}");
        }
        assert_eq!(
            convert("<polygon points='0,1 2,3'/>").unwrap_err().code,
            "INVALID_POINTS"
        );
    }

    #[test]
    fn polygon_closure_counts_toward_the_command_limit() {
        let points = "0,0 ".repeat(MAX_COMMANDS);
        assert!(convert(&format!("<polyline points='{points}'/>")).is_ok());
        let err = convert(&format!("<polygon points='{points}'/>")).unwrap_err();
        assert_eq!(err.code, "TOO_MANY_COMMANDS");
        assert_eq!(err.command, Some(MAX_COMMANDS + 1));
    }

    #[test]
    fn missing_invalid_and_unbounded_dimensions_are_diagnosed() {
        for xml in [
            "<circle/>",
            "<circle r='-1'/>",
            "<ellipse/>",
            "<ellipse rx='0' ry='3'/>",
            "<rect width='1'/>",
            "<rect width='0' height='1'/>",
            "<rect width='2' height='1' rx='-2'/>",
            "<line x1='NaN'/>",
            "<line y1='1e999'/>",
            "<circle r='1e13'/>",
            "<circle cx='1e12' r='1'/>",
            "<rect x='1e12' width='2' height='1'/>",
            "<polyline points='0 1 2 -1e13'/>",
        ] {
            assert_eq!(convert(xml).unwrap_err().exit, 2, "{xml}");
        }
        for xml in ["<line x1='10%'/>", "<circle r='2mm'/>"] {
            let err = convert(xml).unwrap_err();
            assert_eq!((err.exit, err.code), (3, "UNSUPPORTED_UNIT"));
        }
    }
}
