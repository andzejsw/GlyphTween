//! Edits use the same cubic outlines and implicit closing edge as automatic repair.
use super::align::{Contour, MAX_CURVES, MAX_SUBPATHS, contours, finish};
use super::{Error, Geometry, valid_number};
use crate::svg::{Icon, MAX_PATHS, Path};
use kurbo::{Affine, CubicBez, Point};
use serde_json::{Value, json};

const MAX_EDITS: usize = 256;

fn invalid(hint: impl Into<String>) -> Error {
    Error::invalid("INVALID_EDIT", hint)
}

fn index(n: usize, count: usize, kind: &str) -> Result<usize, Error> {
    if n == 0 || n > count {
        return Err(Error::invalid(
            match kind {
                "path" => "INVALID_PATH_INDEX",
                "subpath" => "INVALID_SUBPATH",
                "segment" => "INVALID_SEGMENT",
                _ => "INVALID_POINT",
            },
            format!("Select a {kind} from 1 to {count}. Indices refer to the current geometry."),
        ));
    }
    Ok(n - 1)
}

fn line(p: Point, q: Point) -> CubicBez {
    CubicBez::new(p, p.lerp(q, 1. / 3.), q.lerp(p, 1. / 3.), q)
}

fn straight(c: &CubicBez) -> bool {
    let l = line(c.p0, c.p3);
    let tol = 1e-12 * c.p0.distance(c.p3);
    l.p1.distance(c.p1) <= tol && l.p2.distance(c.p2) <= tol
}

fn xy(p: Point) -> [f64; 2] {
    [p.x, p.y]
}

impl Contour {
    fn point_count(&self) -> usize {
        self.curves.len() + usize::from(!self.closed)
    }

    fn links(&self, i: usize) -> (Option<usize>, Option<usize>) {
        let n = self.curves.len();
        let incoming = if self.closed && i == 0 {
            Some(n - 1)
        } else {
            i.checked_sub(1)
        };
        (incoming, (i < n).then_some(i))
    }

    fn anchor(&self, i: usize) -> Point {
        self.curves
            .get(i)
            .map_or_else(|| self.curves[i - 1].p3, |c| c.p0)
    }

    fn move_to(&mut self, i: usize, target: Point) {
        let delta = target - self.anchor(i);
        let (incoming, outgoing) = self.links(i);
        if let Some(j) = incoming {
            let c = &mut self.curves[j];
            if straight(c) {
                *c = line(c.p0, target);
            } else {
                c.p2 += delta;
                c.p3 = target;
            }
        }
        if let Some(j) = outgoing {
            let c = &mut self.curves[j];
            if straight(c) {
                *c = line(target, c.p3);
            } else {
                c.p1 += delta;
                c.p0 = target;
            }
        }
    }

    fn delete(&mut self, i: usize) -> Result<(), Error> {
        if self.point_count() <= if self.closed { 3 } else { 2 } {
            return Err(invalid("Keep at least two open or three closed anchors."));
        }
        let (incoming, outgoing) = self.links(i);
        if let (Some(a), Some(b)) = (incoming, outgoing) {
            let (left, right) = (self.curves[a], self.curves[b]);
            self.curves[a] = if straight(&left) && straight(&right) {
                line(left.p0, right.p3)
            } else {
                CubicBez::new(left.p0, left.p1, right.p2, right.p3)
            };
        }
        self.curves
            .remove(outgoing.unwrap_or(self.curves.len() - 1));
        Ok(())
    }

    fn insert(&mut self, i: usize, t: f64) -> Result<(), Error> {
        if !(t > 0. && t < 1.) {
            return Err(invalid("Use a segment parameter strictly between 0 and 1."));
        }
        let c = self.curves[i];
        let a = c.p0.lerp(c.p1, t);
        let b = c.p1.lerp(c.p2, t);
        let d = c.p2.lerp(c.p3, t);
        let l = a.lerp(b, t);
        let r = b.lerp(d, t);
        let p = l.lerp(r, t);
        self.curves[i] = CubicBez::new(c.p0, a, l, p);
        self.curves.insert(i + 1, CubicBez::new(p, r, d, c.p3));
        Ok(())
    }

    fn open_at(&mut self, i: usize) -> Result<(), Error> {
        if !self.closed {
            return Err(invalid("The subpath is already open."));
        }
        self.curves.rotate_left(i);
        self.closed = false;
        Ok(())
    }

    fn close(&mut self) -> Result<(), Error> {
        if self.closed {
            return Err(invalid("The subpath is already closed."));
        }
        let (p, q) = (self.curves.last().unwrap().p3, self.curves[0].p0);
        if p != q {
            self.curves.push(line(p, q));
        }
        self.closed = true;
        Ok(())
    }

    fn split_at(&mut self, i: usize, other: Option<usize>) -> Result<Self, Error> {
        let n = self.curves.len();
        if self.closed {
            let j = index(
                other.ok_or_else(|| {
                    invalid("Provide other, a second anchor on the closed outline.")
                })?,
                n,
                "point",
            )?;
            let k = (j + n - i) % n;
            if k < 2 || n - k < 2 || self.anchor(i) == self.anchor(j) {
                return Err(invalid(
                    "Choose two distinct, non-adjacent anchors for the cut.",
                ));
            }
            self.open_at(i)?;
            let mut second = Self {
                curves: self.curves.split_off(k),
                closed: false,
            };
            self.close()?;
            second.close()?;
            Ok(second)
        } else {
            if other.is_some() || i == 0 || i == n {
                return Err(invalid("Split an open path at one interior anchor."));
            }
            Ok(Self {
                curves: self.curves.split_off(i),
                closed: false,
            })
        }
    }

    fn join(&mut self, mut right: Self) -> Result<(), Error> {
        if self.closed != right.closed {
            return Err(invalid("Join two open paths or two matching closed cuts."));
        }
        let a = *self.curves.last().unwrap();
        let b = right.curves[0];
        if self.closed {
            let z = *right.curves.last().unwrap();
            if self.curves.len() < 2
                || right.curves.len() < 2
                || !straight(&a)
                || !straight(&z)
                || a.p0 != z.p3
                || a.p3 != z.p0
            {
                return Err(invalid(
                    "Closed cuts need opposite straight closing edges. Use combine to keep independent outlines.",
                ));
            }
            self.curves.pop();
            right.curves.pop();
        } else if a.p3 != b.p0 {
            self.curves.push(line(a.p3, b.p0));
        }
        self.curves.extend(right.curves);
        Ok(())
    }
}

impl Icon {
    pub(crate) fn points(&self, path: usize, subpath: usize) -> Result<Value, Error> {
        let p = &self.paths[index(path, self.paths.len(), "path")?];
        let list = contours(&p.data).map_err(|e| e.at_path(path))?;
        let c = &list[index(subpath, list.len(), "subpath").map_err(|e| e.at_path(path))?];
        let anchors: Vec<_> = (0..c.point_count())
            .map(|i| {
                let (a, b) = c.links(i);
                json!({"point":i+1,"xy":xy(c.anchor(i)),"in":a.map(|j|xy(c.curves[j].p2)),
                "out":b.map(|j|xy(c.curves[j].p1))})
            })
            .collect();
        Ok(
            json!({"path":path,"subpath":subpath,"paths":self.paths.len(),"subpaths":list.len(),
              "closed":c.closed,"segments":c.curves.len(),"anchors":anchors,"viewBox":self.viewport}),
        )
    }
}

// Required and optional keys drive both the public schema and strict parsing.
// Every operation accepts path. Only contour operations accept subpath.
const ACTIONS: &[(&str, &str, &str)] = &[
    ("move", "point to", "subpath"),
    ("handle", "point side to", "subpath"),
    ("insert", "segment at", "subpath"),
    ("delete", "point", "subpath"),
    ("straighten", "segment", "subpath"),
    ("smooth", "point", "subpath"),
    ("reverse", "", "subpath"),
    ("open", "", "subpath point"),
    ("close", "", "subpath"),
    ("split", "point", "other"),
    ("merge", "", ""),
    ("combine", "", ""),
    ("separate", "", ""),
    ("transform", "matrix", "subpath"),
];

pub(crate) fn edit_schema() -> Value {
    // Share field constraints across operations so tools/list stays small.
    let mut props = json!({"op":{"type":"string"}});
    let mut variants = Vec::new();
    for &(op, required, optional) in ACTIONS {
        let names: Vec<_> = ["op", "path"]
            .into_iter()
            .chain(required.split_whitespace())
            .chain(optional.split_whitespace())
            .collect();
        for &key in &names[1..] {
            if props.get(key).is_some() {
                continue;
            }
            props[key] = match key {
                "to" | "matrix" => {
                    let n = if key == "to" { 2 } else { 6 };
                    json!({"type":"array","minItems":n,"maxItems":n,
                        "items":{"type":"number","minimum":-1e12,"maximum":1e12}})
                }
                "at" => json!({"type":"number","exclusiveMinimum":0,"exclusiveMaximum":1}),
                "side" => json!({"enum":["in","out"]}),
                _ => json!({"type":"integer","minimum":1}),
            };
        }
        let needed: Vec<_> = required.split_whitespace().collect();
        let mut rule = json!({"properties":{"op":{"const":op}},"propertyNames":{"enum":names}});
        if !needed.is_empty() {
            rule["required"] = json!(needed);
        }
        variants.push(rule);
    }
    json!({"type":"array","minItems":1,"maxItems":MAX_EDITS,
        "items":{"type":"object","properties":props,"required":["op"],"oneOf":variants,"additionalProperties":false}})
}

struct Edit<'a> {
    op: &'a str,
    data: &'a Value,
}

impl<'a> Edit<'a> {
    fn parse(data: &'a Value) -> Result<Self, Error> {
        let fields = data
            .as_object()
            .ok_or_else(|| invalid("Each edit must be an object with an op."))?;
        let Some(&(op, required, optional)) = ACTIONS.iter().find(|a| data["op"] == a.0) else {
            return Err(invalid(
                "Choose an op from glyphtween schema --command edit.",
            ));
        };
        for key in required.split_whitespace() {
            if !fields.contains_key(key) {
                return Err(invalid(format!("Missing {key} for {op}.")));
            }
        }
        for key in fields.keys() {
            if key != "op"
                && key != "path"
                && !required
                    .split_whitespace()
                    .chain(optional.split_whitespace())
                    .any(|k| k == key)
            {
                return Err(invalid(format!("Unknown field {key} for {op}.")));
            }
        }
        Ok(Self { op, data })
    }

    fn number(&self, key: &str) -> Result<usize, Error> {
        let Some(v) = self.data.get(key) else {
            return Ok(1);
        };
        v.as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| invalid(format!("Use an integer for {key}.")))
    }

    fn vector<const N: usize>(&self, key: &str) -> Result<[f64; N], Error> {
        let mut values = [0.; N];
        let hint = || invalid(format!("Use {N} numbers between -1e12 and 1e12 for {key}."));
        let a = self.data[key]
            .as_array()
            .filter(|v| v.len() == N)
            .ok_or_else(hint)?;
        for (out, v) in values.iter_mut().zip(a) {
            *out = v.as_f64().filter(|&n| valid_number(n)).ok_or_else(hint)?;
        }
        Ok(values)
    }

    fn point(&self, c: &Contour) -> Result<usize, Error> {
        index(self.number("point")?, c.point_count(), "point")
    }

    fn local(&self, c: &mut Contour) -> Result<(), Error> {
        let count = c.curves.len();
        let segment = || index(self.number("segment")?, count, "segment");
        match self.op {
            "move" => {
                let [x, y] = self.vector("to")?;
                c.move_to(self.point(c)?, Point::new(x, y));
            }
            "handle" => {
                let (a, b) = c.links(self.point(c)?);
                let [x, y] = self.vector("to")?;
                let p = Point::new(x, y);
                match self.data["side"].as_str() {
                    Some("in") => {
                        c.curves[a.ok_or_else(|| {
                            invalid("No incoming handle at the first open point.")
                        })?]
                        .p2 = p
                    }
                    Some("out") => {
                        c.curves[b.ok_or_else(|| {
                            invalid("No outgoing handle at the last open point.")
                        })?]
                        .p1 = p
                    }
                    _ => return Err(invalid("Set side to in or out.")),
                }
            }
            "insert" => c.insert(
                segment()?,
                self.data["at"]
                    .as_f64()
                    .ok_or_else(|| invalid("Set at to a numeric segment parameter."))?,
            )?,
            "delete" => c.delete(self.point(c)?)?,
            "straighten" => {
                let s = &mut c.curves[segment()?];
                *s = line(s.p0, s.p3);
            }
            "smooth" => {
                let i = self.point(c)?;
                let (Some(a), Some(b)) = c.links(i) else {
                    return Err(invalid("Smooth a point with two adjacent segments."));
                };
                let p = c.anchor(i);
                let tangent = (c.curves[b].p3 - c.curves[a].p0) / 6.;
                c.curves[a].p2 = p - tangent;
                c.curves[b].p1 = p + tangent;
            }
            "open" => c.open_at(self.point(c)?)?,
            "close" => c.close()?,
            "reverse" => c.reverse(),
            _ => unreachable!(),
        }
        Ok(())
    }
}

fn edited(list: &[Contour]) -> Result<Geometry, Error> {
    if list.len() > MAX_SUBPATHS || list.iter().any(|c| c.curves.len() > MAX_CURVES) {
        return Err(Error::unsupported(
            "ALIGNMENT_LIMIT",
            format!(
                "Keep at most {MAX_SUBPATHS} subpaths per path and {MAX_CURVES} segments per subpath."
            ),
        ));
    }
    finish(list)
}

impl Icon {
    fn apply_one(&mut self, edit: Edit<'_>, warnings: &mut Vec<String>) -> Result<(), Error> {
        let path = edit.number("path")?;
        let i = index(path, self.paths.len(), "path")?;
        self.modify(i, &edit, warnings)
            .and_then(|_| self.check_size())
            .map_err(|e| e.at_path(path))
    }

    fn modify(
        &mut self,
        i: usize,
        edit: &Edit<'_>,
        warnings: &mut Vec<String>,
    ) -> Result<(), Error> {
        let mut list = contours(&self.paths[i].data)?;
        let only =
            || invalid("Use separate first. Split and merge need a single subpath per path.");
        let warn = || {
            format!(
                "{} on path {} can change fills, stroke joins or opacity at shared edges.",
                edit.op,
                i + 1
            )
        };
        match edit.op {
            "split" => {
                let [c] = list.as_mut_slice() else {
                    return Err(only());
                };
                let other = edit
                    .data
                    .get("other")
                    .map(|_| edit.number("other"))
                    .transpose()?;
                let right = c.split_at(edit.point(c)?, other)?;
                let path = Path {
                    data: edited(&[right])?,
                    style: self.paths[i].style.clone(),
                };
                self.paths.insert(i + 1, path);
                warnings.push(warn());
            }
            "merge" | "combine" => {
                let next = self
                    .paths
                    .get(i + 1)
                    .ok_or_else(|| invalid("Select a path followed by another path."))?;
                if self.paths[i].style != next.style {
                    return Err(Error::invalid(
                        "STYLE_MISMATCH",
                        "Use adjacent paths with identical paint and stroke settings.",
                    ));
                }
                let mut right = contours(&next.data)?;
                if edit.op == "combine" {
                    list.append(&mut right);
                } else {
                    if list.len() != 1 || right.len() != 1 {
                        return Err(only());
                    }
                    list[0].join(right.pop().unwrap())?;
                }
                self.paths.remove(i + 1);
                warnings.push(warn());
            }
            "separate" => {
                if list.len() < 2 {
                    return Err(invalid(
                        "Select a compound path with at least two subpaths.",
                    ));
                }
                let style = &self.paths[i].style;
                let paths = list
                    .iter()
                    .map(|c| {
                        Ok(Path {
                            style: style.clone(),
                            data: edited(std::slice::from_ref(c))?,
                        })
                    })
                    .collect::<Result<Vec<_>, Error>>()?;
                self.paths.splice(i..=i, paths);
                warnings.push(warn());
                return self.check_path_count();
            }
            "transform" => {
                let m = Affine::new(edit.vector("matrix")?);
                let selected = if edit.data.get("subpath").is_some() {
                    let j = index(edit.number("subpath")?, list.len(), "subpath")?;
                    std::slice::from_mut(&mut list[j])
                } else {
                    list.as_mut_slice()
                };
                for c in selected {
                    for curve in &mut c.curves {
                        *curve = m * *curve;
                    }
                }
            }
            _ => {
                let j = index(edit.number("subpath")?, list.len(), "subpath")?;
                edit.local(&mut list[j])?;
            }
        }
        self.paths[i].data = edited(&list)?;
        self.check_path_count()
    }

    fn check_path_count(&self) -> Result<(), Error> {
        if self.paths.len() > MAX_PATHS {
            Err(Error::unsupported(
                "TOO_MANY_PATHS",
                format!("Keep at most {MAX_PATHS} paths per icon."),
            ))
        } else {
            Ok(())
        }
    }

    // Consume a private icon. No intermediate state escapes a failed sequence.
    pub(crate) fn apply_edits(mut self, ops: &Value, include_svg: bool) -> Result<Value, Error> {
        let ops = ops
            .as_array()
            .filter(|a| (1..=MAX_EDITS).contains(&a.len()))
            .ok_or_else(|| invalid(format!("Provide an array of 1 to {MAX_EDITS} edits.")))?;
        let mut warnings = Vec::new();
        for (i, data) in ops.iter().enumerate() {
            Edit::parse(data)
                .and_then(|e| self.apply_one(e, &mut warnings))
                .map_err(|mut e| {
                    e.hint = format!("Edit {}. {}", i + 1, e.hint);
                    e.at_command(i + 1)
                })?;
        }
        let mut result = json!({"edits":ops.len(),"paths":self.paths.len(),"warnings":warnings});
        if include_svg {
            result["svg"] = Value::String(self.render());
        }
        Ok(result)
    }
}
