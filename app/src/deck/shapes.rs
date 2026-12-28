//! The outlines of Office's ready-made shapes, by the formulas of the file format
//! (ECMA-376, `presetShapeDefinitions.xml`). The rare ones are drawn as boxes.

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use vello_cpu::kurbo::{Arc, BezPath, Ellipse, Point, Rect, RoundedRect, RoundedRectRadii, Shape as _, Vec2};

/// A path, how it is filled (0 as the shape is, below that darker, above it lighter),
/// and whether it has a line
pub type Part = (BezPath, Option<f32>, bool);

const FULL: Option<f32> = Some(0.0);

const FINE: f64 = 0.02;

fn polygon(points: &[(f64, f64)]) -> BezPath {
    let mut p = open(points);
    p.close_path();
    p
}
fn open(points: &[(f64, f64)]) -> BezPath {
    let mut p = BezPath::new();
    for (i, at) in points.iter().enumerate() {
        if i == 0 { p.move_to(*at) } else { p.line_to(*at) }
    }
    p
}
/// Goes on along an ellipse from where the path is: from one angle, so far
fn arc(p: &mut BezPath, rx: f64, ry: f64, from: f64, sweep: f64) {
    let Some(at) = p.current_position() else { return };
    let center = Point::new(at.x - rx * from.cos(), at.y - ry * from.sin());
    Arc::new(center, Vec2::new(rx, ry), from, sweep, 0.0).to_cubic_beziers(FINE, |a, b, c| p.curve_to(a, b, c));
}
fn star(points: usize, w: f64, h: f64, inner: f64, stretch: (f64, f64), down: f64) -> BezPath {
    let (cx, cy) = (w / 2.0, h / 2.0 * down);
    let (rx, ry) = (w / 2.0 * stretch.0, h / 2.0 * stretch.1);
    let list: Vec<(f64, f64)> = (0..points * 2)
        .map(|i| {
            let a = -FRAC_PI_2 + PI * i as f64 / points as f64;
            let k = if i % 2 == 0 { 1.0 } else { inner };
            (cx + rx * k * a.cos(), cy + ry * k * a.sin())
        })
        .collect();
    polygon(&list)
}

/// The outline of a shape of this size. `adjust` are the numbers of its yellow handles.
pub fn outline(name: &str, adjust: &[(String, f64)], w: f64, h: f64) -> Vec<Part> {
    let adj = |k: &str, or: f64| adjust.iter().find(|(n, _)| n == k).map_or(or, |(_, v)| *v) / 100000.0;
    let s = w.min(h);
    let (cx, cy) = (w / 2.0, h / 2.0);
    let whole = |p: BezPath| vec![(p, FULL, true)];
    let poly = |list: &[(f64, f64)]| vec![(polygon(list), FULL, true)];
    let rounded = |a: f64, b: f64, c: f64, d: f64| vec![(RoundedRect::new(0.0, 0.0, w, h, RoundedRectRadii::new(a, b, c, d)).to_path(FINE), FULL, true)];
    match name {
        "rect" | "flowChartProcess" | "textPlain" | "actionButtonBlank" => whole(Rect::new(0.0, 0.0, w, h).to_path(FINE)),
        "ellipse" | "flowChartConnector" => whole(Ellipse::new((cx, cy), (cx, cy), 0.0).to_path(FINE)),
        "roundRect" => {
            let r = s * adj("adj", 16667.0).clamp(0.0, 0.5);
            rounded(r, r, r, r)
        }
        "flowChartAlternateProcess" => rounded(s / 6.0, s / 6.0, s / 6.0, s / 6.0),
        "round1Rect" => rounded(0.0, s * adj("adj", 16667.0).clamp(0.0, 0.5), 0.0, 0.0),
        "round2SameRect" => {
            let (a, b) = (s * adj("adj1", 16667.0).clamp(0.0, 0.5), s * adj("adj2", 0.0).clamp(0.0, 0.5));
            rounded(a, a, b, b)
        }
        "round2DiagRect" => {
            let (a, b) = (s * adj("adj1", 16667.0).clamp(0.0, 0.5), s * adj("adj2", 0.0).clamp(0.0, 0.5));
            rounded(a, b, a, b)
        }
        "flowChartTerminator" => rounded(cy.min(cx), cy.min(cx), cy.min(cx), cy.min(cx)),
        "snip1Rect" => {
            let d = s * adj("adj", 16667.0).clamp(0.0, 0.5);
            poly(&[(0.0, 0.0), (w - d, 0.0), (w, d), (w, h), (0.0, h)])
        }
        "snip2SameRect" => {
            let (a, b) = (s * adj("adj1", 16667.0).clamp(0.0, 0.5), s * adj("adj2", 0.0).clamp(0.0, 0.5));
            poly(&[(a, 0.0), (w - a, 0.0), (w, a), (w, h - b), (w - b, h), (b, h), (0.0, h - b), (0.0, a)])
        }
        "snip2DiagRect" => {
            let (a, b) = (s * adj("adj1", 0.0).clamp(0.0, 0.5), s * adj("adj2", 16667.0).clamp(0.0, 0.5));
            poly(&[(a, 0.0), (w - b, 0.0), (w, b), (w, h - a), (w - a, h), (b, h), (0.0, h - b), (0.0, a)])
        }
        "triangle" | "flowChartExtract" => {
            let x = w * if name == "triangle" { adj("adj", 50000.0).clamp(0.0, 1.0) } else { 0.5 };
            poly(&[(x, 0.0), (w, h), (0.0, h)])
        }
        "rtTriangle" => poly(&[(0.0, 0.0), (w, h), (0.0, h)]),
        "flowChartMerge" => poly(&[(0.0, 0.0), (w, 0.0), (cx, h)]),
        "diamond" | "flowChartDecision" => poly(&[(cx, 0.0), (w, cy), (cx, h), (0.0, cy)]),
        "parallelogram" => {
            let x = (s * adj("adj", 25000.0)).clamp(0.0, w);
            poly(&[(0.0, h), (x, 0.0), (w, 0.0), (w - x, h)])
        }
        "flowChartInputOutput" => poly(&[(0.0, h), (w / 5.0, 0.0), (w, 0.0), (w * 0.8, h)]),
        "trapezoid" => {
            let x = (s * adj("adj", 25000.0)).clamp(0.0, cx);
            poly(&[(0.0, h), (x, 0.0), (w - x, 0.0), (w, h)])
        }
        "flowChartManualOperation" => poly(&[(0.0, 0.0), (w, 0.0), (w * 0.8, h), (w / 5.0, h)]),
        "flowChartManualInput" => poly(&[(0.0, h / 5.0), (w, 0.0), (w, h), (0.0, h)]),
        "flowChartOffpageConnector" => poly(&[(0.0, 0.0), (w, 0.0), (w, h * 0.8), (cx, h), (0.0, h * 0.8)]),
        "flowChartPreparation" => poly(&[(0.0, cy), (w / 5.0, 0.0), (w * 0.8, 0.0), (w, cy), (w * 0.8, h), (w / 5.0, h)]),
        "flowChartCard" => poly(&[(0.0, h / 5.0), (w / 5.0, 0.0), (w, 0.0), (w, h), (0.0, h)]),
        "flowChartPredefinedProcess" => {
            let mut list = whole(Rect::new(0.0, 0.0, w, h).to_path(FINE));
            list.push((open(&[(w / 8.0, 0.0), (w / 8.0, h)]), None, true));
            list.push((open(&[(w * 0.875, 0.0), (w * 0.875, h)]), None, true));
            list
        }
        "flowChartInternalStorage" => {
            let mut list = whole(Rect::new(0.0, 0.0, w, h).to_path(FINE));
            list.push((open(&[(w / 8.0, 0.0), (w / 8.0, h)]), None, true));
            list.push((open(&[(0.0, h / 8.0), (w, h / 8.0)]), None, true));
            list
        }
        "flowChartDocument" => {
            let mut p = open(&[(0.0, 0.0), (w, 0.0), (w, h * 0.802)]);
            p.curve_to((w * 0.5, h * 0.802), (w * 0.5, h * 1.128), (0.0, h * 0.934));
            p.close_path();
            whole(p)
        }
        "flowChartDelay" => {
            let mut p = open(&[(0.0, 0.0), (cx, 0.0)]);
            arc(&mut p, cx, cy, -FRAC_PI_2, PI);
            p.line_to((0.0, h));
            p.close_path();
            whole(p)
        }
        "pentagon" => {
            let mut p = star_corners(5, w, h, 1.05146, 1.10557);
            p.close_path();
            whole(p)
        }
        "hexagon" => {
            let x = (s * adj("adj", 25000.0)).clamp(0.0, cx);
            poly(&[(0.0, cy), (x, 0.0), (w - x, 0.0), (w, cy), (w - x, h), (x, h)])
        }
        "heptagon" => {
            let mut p = star_corners(7, w, h, 1.02572, 1.05210);
            p.close_path();
            whole(p)
        }
        "octagon" => {
            let x = s * adj("adj", 29289.0).clamp(0.0, 0.5);
            poly(&[(0.0, x), (x, 0.0), (w - x, 0.0), (w, x), (w, h - x), (w - x, h), (x, h), (0.0, h - x)])
        }
        "decagon" => {
            let list: Vec<(f64, f64)> = (0..10).map(|i| PI * f64::from(i) / 5.0).map(|a| (cx + cx * a.cos(), cy + cy * 1.05146 * a.sin())).collect();
            poly(&list)
        }
        "dodecagon" => {
            let list: Vec<(f64, f64)> = (0..12).map(|i| PI * (f64::from(i) + 0.5) / 6.0).map(|a| (cx + cx * 1.0353 * a.cos(), cy + cy * 1.0353 * a.sin())).collect();
            poly(&list)
        }
        "plus" => {
            let d = s * adj("adj", 25000.0).clamp(0.0, 0.5);
            poly(&[(0.0, d), (d, d), (d, 0.0), (w - d, 0.0), (w - d, d), (w, d), (w, h - d), (w - d, h - d), (w - d, h), (d, h), (d, h - d), (0.0, h - d)])
        }
        "homePlate" => {
            let d = (s * adj("adj", 50000.0)).clamp(0.0, w);
            poly(&[(0.0, 0.0), (w - d, 0.0), (w, cy), (w - d, h), (0.0, h)])
        }
        "chevron" => {
            let d = (s * adj("adj", 50000.0)).clamp(0.0, w);
            poly(&[(0.0, 0.0), (w - d, 0.0), (w, cy), (w - d, h), (0.0, h), (d, cy)])
        }
        "rightArrow" | "notchedRightArrow" | "stripedRightArrow" => {
            let (d, y) = ((s * adj("adj2", 50000.0)).clamp(0.0, w), cy * adj("adj1", 50000.0).clamp(0.0, 1.0));
            let head = [(w - d, cy - y), (w - d, 0.0), (w, cy), (w - d, h), (w - d, cy + y)];
            match name {
                "rightArrow" => poly(&[&[(0.0, cy - y)][..], &head, &[(0.0, cy + y)]].concat()),
                "notchedRightArrow" => poly(&[&[(0.0, cy - y)][..], &head, &[(0.0, cy + y), (y * d / cy.max(0.01), cy)]].concat()),
                _ => {
                    let u = s / 32.0;
                    let bar = |a: f64, b: f64| (polygon(&[(a, cy - y), (b, cy - y), (b, cy + y), (a, cy + y)]), FULL, true);
                    vec![bar(0.0, u), bar(u * 2.0, u * 4.0), (polygon(&[&[(u * 5.0, cy - y)][..], &head, &[(u * 5.0, cy + y)]].concat()), FULL, true)]
                }
            }
        }
        "leftArrow" => {
            let (d, y) = ((s * adj("adj2", 50000.0)).clamp(0.0, w), cy * adj("adj1", 50000.0).clamp(0.0, 1.0));
            poly(&[(w, cy - y), (d, cy - y), (d, 0.0), (0.0, cy), (d, h), (d, cy + y), (w, cy + y)])
        }
        "upArrow" => {
            let (d, x) = ((s * adj("adj2", 50000.0)).clamp(0.0, h), cx * adj("adj1", 50000.0).clamp(0.0, 1.0));
            poly(&[(cx - x, h), (cx - x, d), (0.0, d), (cx, 0.0), (w, d), (cx + x, d), (cx + x, h)])
        }
        "downArrow" => {
            let (d, x) = ((s * adj("adj2", 50000.0)).clamp(0.0, h), cx * adj("adj1", 50000.0).clamp(0.0, 1.0));
            poly(&[(cx - x, 0.0), (cx - x, h - d), (0.0, h - d), (cx, h), (w, h - d), (cx + x, h - d), (cx + x, 0.0)])
        }
        "leftRightArrow" => {
            let (d, y) = ((s * adj("adj2", 50000.0)).clamp(0.0, cx), cy * adj("adj1", 50000.0).clamp(0.0, 1.0));
            poly(&[(0.0, cy), (d, 0.0), (d, cy - y), (w - d, cy - y), (w - d, 0.0), (w, cy), (w - d, h), (w - d, cy + y), (d, cy + y), (d, h)])
        }
        "upDownArrow" => {
            let (d, x) = ((s * adj("adj2", 50000.0)).clamp(0.0, cy), cx * adj("adj1", 50000.0).clamp(0.0, 1.0));
            poly(&[(cx, 0.0), (w, d), (cx + x, d), (cx + x, h - d), (w, h - d), (cx, h), (0.0, h - d), (cx - x, h - d), (cx - x, d), (0.0, d)])
        }
        "star4" => whole(star(4, w, h, 2.0 * adj("adj", 12500.0), (1.0, 1.0), 1.0)),
        "star5" => whole(star(5, w, h, 2.0 * adj("adj", 19098.0), (1.05146, 1.10557), 1.10557)),
        "star6" => whole(star(6, w, h, 2.0 * adj("adj", 28868.0), (1.1547, 1.0), 1.0)),
        "star7" => whole(star(7, w, h, 2.0 * adj("adj", 34601.0), (1.02572, 1.0521), 1.0521)),
        "star8" => whole(star(8, w, h, 2.0 * adj("adj", 37500.0), (1.0, 1.0), 1.0)),
        "star10" => whole(star(10, w, h, 2.0 * adj("adj", 42533.0), (1.05146, 1.0), 1.0)),
        "star12" => whole(star(12, w, h, 2.0 * adj("adj", 37500.0), (1.0, 1.0), 1.0)),
        "star16" => whole(star(16, w, h, 2.0 * adj("adj", 37500.0), (1.0, 1.0), 1.0)),
        "star24" => whole(star(24, w, h, 2.0 * adj("adj", 37500.0), (1.0, 1.0), 1.0)),
        "star32" => whole(star(32, w, h, 2.0 * adj("adj", 37500.0), (1.0, 1.0), 1.0)),
        "line" | "straightConnector1" => vec![(open(&[(0.0, 0.0), (w, h)]), None, true)],
        "bentConnector2" => vec![(open(&[(0.0, 0.0), (w, 0.0), (w, h)]), None, true)],
        "bentConnector3" | "bentConnector4" | "bentConnector5" => {
            let x = w * adj("adj1", 50000.0);
            vec![(open(&[(0.0, 0.0), (x, 0.0), (x, h), (w, h)]), None, true)]
        }
        "curvedConnector2" => {
            let mut p = open(&[(0.0, 0.0)]);
            p.curve_to((cx, 0.0), (w, cy), (w, h));
            vec![(p, None, true)]
        }
        "curvedConnector3" | "curvedConnector4" | "curvedConnector5" => {
            let x = w * adj("adj1", 50000.0);
            let mut p = open(&[(0.0, 0.0)]);
            p.curve_to((x / 2.0, 0.0), (x, h / 4.0), (x, cy));
            p.curve_to((x, h * 0.75), ((x + w) / 2.0, h), (w, h));
            vec![(p, None, true)]
        }
        "can" | "flowChartMagneticDisk" => {
            let y = if name == "can" { (s * adj("adj", 25000.0) / 2.0).clamp(0.0, cy) } else { h / 6.0 };
            let mut body = open(&[(0.0, y)]);
            arc(&mut body, cx, y, PI, -PI);
            body.line_to((w, h - y));
            arc(&mut body, cx, y, 0.0, PI);
            body.close_path();
            let mut top = open(&[(0.0, y)]);
            arc(&mut top, cx, y, PI, TAU);
            vec![(body, FULL, true), (top, Some(0.4), true)]
        }
        "cube" => {
            let d = s * adj("adj", 25000.0).clamp(0.0, 1.0);
            vec![
                (polygon(&[(0.0, d), (w - d, d), (w - d, h), (0.0, h)]), FULL, true),
                (polygon(&[(0.0, d), (d, 0.0), (w, 0.0), (w - d, d)]), Some(0.2), true),
                (polygon(&[(w - d, d), (w, 0.0), (w, h - d), (w - d, h)]), Some(-0.2), true),
            ]
        }
        "bevel" => {
            let d = s * adj("adj", 12500.0).clamp(0.0, 0.5);
            let (a, b, c, e) = ((0.0, 0.0), (w, 0.0), (w, h), (0.0, h));
            let (i, j, k, l) = ((d, d), (w - d, d), (w - d, h - d), (d, h - d));
            vec![
                (polygon(&[i, j, k, l]), FULL, true),
                (polygon(&[a, b, j, i]), Some(0.2), true),
                (polygon(&[e, l, k, c]), Some(-0.2), true),
                (polygon(&[a, i, l, e]), Some(0.4), true),
                (polygon(&[b, c, k, j]), Some(-0.4), true),
            ]
        }
        "frame" => {
            let d = s * adj("adj1", 12500.0).clamp(0.0, 0.5);
            let mut p = polygon(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]);
            p.extend(polygon(&[(d, d), (d, h - d), (w - d, h - d), (w - d, d)]));
            whole(p)
        }
        "halfFrame" => {
            let (a, b) = (s * adj("adj1", 33333.0), s * adj("adj2", 33333.0));
            poly(&[(0.0, 0.0), (w, 0.0), (w - a * w / h.max(0.01), a), (b, a), (b, h - b * h / w.max(0.01)), (0.0, h)])
        }
        "corner" => {
            let (a, b) = (s * adj("adj1", 50000.0), s * adj("adj2", 50000.0));
            poly(&[(0.0, 0.0), (b, 0.0), (b, h - a), (w, h - a), (w, h), (0.0, h)])
        }
        "diagStripe" => {
            let k = adj("adj", 50000.0);
            poly(&[(0.0, h * k), (w * k, 0.0), (w, 0.0), (0.0, h)])
        }
        "donut" | "noSmoking" => {
            let d = s * adj("adj", if name == "donut" { 25000.0 } else { 18750.0 }).clamp(0.0, 0.5);
            let mut p = Ellipse::new((cx, cy), (cx, cy), 0.0).to_path(FINE);
            let inside = Ellipse::new((cx, cy), ((cx - d).max(0.0), (cy - d).max(0.0)), 0.0).to_path(FINE);
            p.extend(inside.reverse_subpaths());
            let mut list = whole(p);
            if name == "noSmoking" {
                let a = PI / 4.0;
                let (ix, iy) = (cx - d, cy - d);
                let mut bar = BezPath::new();
                let off = (d / 2.0 / ix.min(iy).max(0.01)).min(1.0).asin();
                let on = |t: f64| (cx + ix * t.cos(), cy + iy * t.sin());
                bar.move_to(on(a - off));
                bar.line_to(on(PI + a + off));
                bar.line_to(on(PI + a - off));
                bar.line_to(on(a + off));
                bar.close_path();
                list.push((bar, FULL, true));
            }
            list
        }
        "pie" | "chord" | "arc" | "blockArc" => {
            let angle = |k: &str, or: f64| adjust.iter().find(|(n, _)| n == k).map_or(or, |(_, v)| *v) / 60000.0 * PI / 180.0;
            let (from, to) = match name {
                "pie" => (angle("adj1", 0.0), angle("adj2", 16200000.0)),
                "chord" => (angle("adj1", 2700000.0), angle("adj2", 16200000.0)),
                "arc" => (angle("adj1", 16200000.0), angle("adj2", 0.0)),
                _ => (angle("adj1", 10800000.0), angle("adj2", 0.0)),
            };
            let sweep = (to - from).rem_euclid(TAU);
            // (angles of a stretched circle are those one sees)
            let real = |a: f64| (a.sin() * cx).atan2(a.cos() * cy) + if a.abs() > PI { (a / TAU).round() * TAU } else { 0.0 };
            let (a, end) = (real(from), real(from + sweep));
            let sweep = if end >= a { end - a } else { end - a + TAU };
            let mut p = open(&[(cx + cx * a.cos(), cy + cy * a.sin())]);
            arc(&mut p, cx, cy, a, sweep);
            match name {
                "arc" => {
                    let mut area = p.clone();
                    area.line_to((cx, cy));
                    area.close_path();
                    return vec![(area, FULL, false), (p, None, true)];
                }
                "pie" => p.line_to((cx, cy)),
                "blockArc" => {
                    let d = s * adj("adj3", 25000.0).clamp(0.0, 0.5);
                    let e = a + sweep;
                    p.line_to((cx + (cx - d) * e.cos(), cy + (cy - d) * e.sin()));
                    arc(&mut p, cx - d, cy - d, e, -sweep);
                }
                _ => {}
            }
            p.close_path();
            whole(p)
        }
        "teardrop" => {
            let k = adj("adj", 100000.0);
            let mut p = open(&[(0.0, cy)]);
            arc(&mut p, cx, cy, PI, FRAC_PI_2);
            p.quad_to((cx + cx * k / 2.0, 0.0), (cx + cx * k, cy - cy * k));
            p.quad_to((w, cy - cy * k / 2.0), (w, cy));
            arc(&mut p, cx, cy, 0.0, PI);
            p.close_path();
            whole(p)
        }
        "heart" => {
            let mut p = open(&[(cx, h / 4.0)]);
            let (x1, x2) = (cx - w * 49.0 / 48.0, cx - w * 10.0 / 48.0);
            let (x3, x4) = (cx + w * 10.0 / 48.0, cx + w * 49.0 / 48.0);
            p.curve_to((x3, -h / 3.0), (x4, h / 4.0), (cx, h));
            p.curve_to((x1, h / 4.0), (x2, -h / 3.0), (cx, h / 4.0));
            p.close_path();
            whole(p)
        }
        "lightningBolt" => {
            let list = [(8472, 0), (12860, 6080), (11050, 6797), (16577, 12007), (14767, 12877), (21600, 21600), (10012, 14915), (12222, 13987), (5022, 9705), (7602, 8382), (0, 3890)];
            poly(&list.map(|(x, y)| (w * f64::from(x) / 21600.0, h * f64::from(y) / 21600.0)))
        }
        "moon" => {
            let k = adj("adj", 50000.0).clamp(0.0, 0.875);
            let mut p = open(&[(w, h)]);
            arc(&mut p, w, cy, FRAC_PI_2, PI);
            p.curve_to((w * k * 0.65 + w * 0.35 * k, h * 0.2), (w * k * 0.65 + w * 0.35 * k, h * 0.8), (w, h));
            p.close_path();
            whole(p)
        }
        "plaque" => {
            let d = s * adj("adj", 16667.0).clamp(0.0, 0.5);
            let mut p = open(&[(0.0, d)]);
            arc(&mut p, d, d, FRAC_PI_2, -FRAC_PI_2);
            p.line_to((w - d, 0.0));
            arc(&mut p, d, d, PI, -FRAC_PI_2);
            p.line_to((w, h - d));
            arc(&mut p, d, d, -FRAC_PI_2, -FRAC_PI_2);
            p.line_to((d, h));
            arc(&mut p, d, d, 0.0, -FRAC_PI_2);
            p.close_path();
            whole(p)
        }
        "foldedCorner" => {
            let d = s * adj("adj", 16667.0).clamp(0.0, 0.5);
            let mut list = poly(&[(0.0, 0.0), (w, 0.0), (w, h - d), (w - d, h), (0.0, h)]);
            list.push((polygon(&[(w - d, h), (w - d * 0.8, h - d * 0.8), (w, h - d)]), Some(-0.2), true));
            list
        }
        "leftBracket" | "rightBracket" | "bracketPair" => {
            let r = (s * adj("adj", if name == "bracketPair" { 16667.0 } else { 8333.0 })).clamp(0.0, cy);
            let rx = if name == "bracketPair" { r } else { w };
            let left = |x: f64| {
                let mut p = open(&[(x + rx, 0.0)]);
                arc(&mut p, rx, r, -FRAC_PI_2, -FRAC_PI_2);
                p.line_to((x, h - r));
                arc(&mut p, rx, r, PI, -FRAC_PI_2);
                p
            };
            let right = |x: f64| {
                let mut p = open(&[(x - rx, 0.0)]);
                arc(&mut p, rx, r, -FRAC_PI_2, FRAC_PI_2);
                p.line_to((x, h - r));
                arc(&mut p, rx, r, 0.0, FRAC_PI_2);
                p
            };
            match name {
                "leftBracket" => vec![(left(0.0), FULL, true)],
                "rightBracket" => vec![(right(w), FULL, true)],
                _ => vec![(left(0.0), None, true), (right(w), None, true)],
            }
        }
        "leftBrace" | "rightBrace" | "bracePair" => {
            let pair = name == "bracePair";
            let r = (s * if pair { adj("adj", 8333.0) } else { adj("adj1", 8333.0) }).clamp(0.0, cy / 2.0);
            let (rx, y) = if pair { (r, cy) } else { (cx, h * adj("adj2", 50000.0)) };
            let left = |x: f64| {
                let mut p = open(&[(x + rx * 2.0, h)]);
                arc(&mut p, rx, r, FRAC_PI_2, FRAC_PI_2);
                p.line_to((x + rx, y + r));
                arc(&mut p, rx, r, 0.0, -FRAC_PI_2);
                arc(&mut p, rx, r, FRAC_PI_2, -FRAC_PI_2);
                p.line_to((x + rx, r));
                arc(&mut p, rx, r, PI, FRAC_PI_2);
                p
            };
            let right = |x: f64| {
                let mut p = open(&[(x - rx * 2.0, 0.0)]);
                arc(&mut p, rx, r, -FRAC_PI_2, FRAC_PI_2);
                p.line_to((x - rx, y - r));
                arc(&mut p, rx, r, PI, -FRAC_PI_2);
                arc(&mut p, rx, r, -FRAC_PI_2, -FRAC_PI_2);
                p.line_to((x - rx, h - r));
                arc(&mut p, rx, r, 0.0, FRAC_PI_2);
                p
            };
            match name {
                "leftBrace" => vec![(left(0.0), None, true)],
                "rightBrace" => vec![(right(w), None, true)],
                _ => vec![(left(0.0), None, true), (right(w), None, true)],
            }
        }
        "wedgeRectCallout" | "wedgeRoundRectCallout" => {
            let (dx, dy) = (w * adj("adj1", -20833.0), h * adj("adj2", 62500.0));
            let (px, py) = (cx + dx, cy + dy);
            let upright = dy.abs() > (dx * h / w.max(0.01)).abs();
            let r = if name == "wedgeRectCallout" { 0.0 } else { s * adj("adj3", 16667.0).clamp(0.0, 0.5) };
            let (x1, x2) = if dx > 0.0 { (w * 7.0 / 12.0, w * 10.0 / 12.0) } else { (w / 6.0, w * 5.0 / 12.0) };
            let (y1, y2) = if dy > 0.0 { (h * 7.0 / 12.0, h * 10.0 / 12.0) } else { (h / 6.0, h * 5.0 / 12.0) };
            let mut p = open(&[(r, 0.0)]);
            let tip = |p: &mut BezPath, on: bool, a: (f64, f64), b: (f64, f64)| {
                if on {
                    p.line_to(a);
                    p.line_to((px, py));
                    p.line_to(b);
                }
            };
            tip(&mut p, upright && dy <= 0.0, (x1, 0.0), (x2, 0.0));
            p.line_to((w - r, 0.0));
            arc(&mut p, r, r, -FRAC_PI_2, FRAC_PI_2);
            tip(&mut p, !upright && dx > 0.0, (w, y1), (w, y2));
            p.line_to((w, h - r));
            arc(&mut p, r, r, 0.0, FRAC_PI_2);
            tip(&mut p, upright && dy > 0.0, (x2, h), (x1, h));
            p.line_to((r, h));
            arc(&mut p, r, r, FRAC_PI_2, FRAC_PI_2);
            tip(&mut p, !upright && dx <= 0.0, (0.0, y2), (0.0, y1));
            p.line_to((0.0, r));
            arc(&mut p, r, r, PI, FRAC_PI_2);
            p.close_path();
            whole(p)
        }
        "wedgeEllipseCallout" => {
            let (dx, dy) = (w * adj("adj1", -20833.0), h * adj("adj2", 62500.0));
            let at = (dy * w).atan2(dx * h);
            let gap = PI * 11.0 / 180.0;
            let mut p = open(&[(cx + dx, cy + dy), (cx + cx * (at + gap).cos(), cy + cy * (at + gap).sin())]);
            arc(&mut p, cx, cy, at + gap, TAU - gap * 2.0);
            p.close_path();
            whole(p)
        }
        "cloud" | "cloudCallout" => {
            // (round lumps on an ellipse, much like Office's)
            let lumps = 11;
            let on = |i: usize| {
                let a = -FRAC_PI_2 + TAU * i as f64 / lumps as f64;
                (cx + cx * 0.79 * a.cos(), cy + cy * 0.78 * a.sin())
            };
            let mut p = open(&[on(0)]);
            for i in 0..lumps {
                let (a, b) = (on(i), on(i + 1));
                let (mx, my) = ((a.0 + b.0) / 2.0 - cx, (a.1 + b.1) / 2.0 - cy);
                let out = |q: (f64, f64)| (q.0 + mx * 0.42, q.1 + my * 0.42);
                p.curve_to(out(a), out(b), b);
            }
            p.close_path();
            let mut list = whole(p);
            if name == "cloudCallout" {
                let (dx, dy) = (w * adj("adj1", -20833.0), h * adj("adj2", 62500.0));
                for (k, r) in [(0.72, 0.06), (0.87, 0.04), (1.0, 0.025)] {
                    list.push((Ellipse::new((cx + dx * k, cy + dy * k), (s * r, s * r), 0.0).to_path(FINE), FULL, true));
                }
            }
            list
        }
        "sun" => {
            let k = adj("adj", 25000.0).clamp(0.125, 0.46875);
            let (rx, ry) = (cx - w * k, cy - h * k);
            let mut list = whole(Ellipse::new((cx, cy), (rx, ry), 0.0).to_path(FINE));
            for i in 0..8 {
                let a = PI / 4.0 * f64::from(i);
                let on = |t: f64, k: f64| (cx + cx * k * t.cos(), cy + cy * k * t.sin());
                let (near, wide) = (1.0 - 1.5 * k, 0.16);
                list.push((polygon(&[on(a, 1.0), on(a - wide, near + 0.12), on(a + wide, near + 0.12)]), FULL, true));
            }
            list
        }
        "smileyFace" => {
            let mut list = whole(Ellipse::new((cx, cy), (cx, cy), 0.0).to_path(FINE));
            for x in [w * 6215.0 / 21600.0 + w * 1125.0 / 21600.0, w * 13135.0 / 21600.0 + w * 1125.0 / 21600.0] {
                list.push((Ellipse::new((x, h * 7570.0 / 21600.0), (w * 1125.0 / 21600.0, h * 1125.0 / 21600.0), 0.0).to_path(FINE), Some(-0.2), true));
            }
            let d = h * adj("adj", 4653.0).clamp(-0.04653, 0.04653);
            let y = h * 16515.0 / 21600.0;
            let mut p = open(&[(w * 4969.0 / 21600.0, y - d)]);
            p.quad_to((cx, y + d * 3.0), (w * 16640.0 / 21600.0, y - d));
            list.push((p, None, true));
            list
        }
        "mathPlus" => {
            let d = s * adj("adj1", 23520.0) / 2.0;
            let (x, y) = (w * 73490.0 / 200000.0, h * 73490.0 / 200000.0);
            poly(&[(cx - x, cy - d), (cx - d, cy - d), (cx - d, cy - y), (cx + d, cy - y), (cx + d, cy - d), (cx + x, cy - d), (cx + x, cy + d), (cx + d, cy + d), (cx + d, cy + y), (cx - d, cy + y), (cx - d, cy + d), (cx - x, cy + d)])
        }
        "mathMinus" => {
            let (d, x) = (h * adj("adj1", 23520.0) / 2.0, w * 73490.0 / 200000.0);
            poly(&[(cx - x, cy - d), (cx + x, cy - d), (cx + x, cy + d), (cx - x, cy + d)])
        }
        "mathEqual" => {
            let (d, g, x) = (h * adj("adj1", 23520.0), h * adj("adj2", 11760.0) / 2.0, w * 73490.0 / 200000.0);
            let bar = |a: f64, b: f64| (polygon(&[(cx - x, a), (cx + x, a), (cx + x, b), (cx - x, b)]), FULL, true);
            vec![bar(cy - g - d, cy - g), bar(cy + g, cy + g + d)]
        }
        "mathMultiply" => {
            let d = s * adj("adj1", 23520.0) / 2.0;
            let long = w.hypot(h) * 0.51965 / 2.0;
            let turn = h.atan2(w);
            let on = |x: f64, y: f64, a: f64| (cx + x * a.cos() - y * a.sin(), cy + x * a.sin() + y * a.cos());
            let bar = |a: f64| (polygon(&[on(-long, -d, a), on(long, -d, a), on(long, d, a), on(-long, d, a)]), FULL, true);
            vec![bar(turn), bar(-turn)]
        }
        _ => whole(Rect::new(0.0, 0.0, w, h).to_path(FINE)),
    }
}

/// The corners of a regular polygon that stands on a side
fn star_corners(n: usize, w: f64, h: f64, hf: f64, vf: f64) -> BezPath {
    let list: Vec<(f64, f64)> = (0..n).map(|i| -FRAC_PI_2 + TAU * i as f64 / n as f64).map(|a| (w / 2.0 + w / 2.0 * hf * a.cos(), h / 2.0 * vf + h / 2.0 * vf * a.sin())).collect();
    open(&list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stay_within_their_box() {
        for name in [
            "rect", "ellipse", "roundRect", "triangle", "diamond", "pentagon", "hexagon", "heptagon", "octagon", "decagon", "dodecagon", "plus", "homePlate", "chevron", "rightArrow", "leftArrow",
            "upArrow", "downArrow", "leftRightArrow", "star4", "star5", "star6", "star7", "star8", "star12", "can", "cube", "donut", "noSmoking", "teardrop", "heart", "lightningBolt", "moon", "plaque",
            "leftBrace", "rightBrace", "bracePair", "leftBracket", "bracketPair", "blockArc", "pie", "chord", "arc", "cloud", "sun", "smileyFace", "mathPlus", "mathMultiply", "frame", "flowChartDocument",
            "flowChartDelay", "flowChartTerminator", "unknown",
        ] {
            let parts = outline(name, &[], 200.0, 100.0);
            assert!(!parts.is_empty());
            for (p, ..) in parts {
                let b = p.bounding_box();
                assert!(b.x0 > -1.0 && b.y0 > -1.0 && b.x1 < 201.0 && b.y1 < 101.0, "{name} {b:?}");
                assert!(b.width() > 1.0 || b.height() > 1.0, "{name}");
            }
        }
    }

    #[test]
    fn follow_their_handles() {
        let wide = |v: f64| outline("round2SameRect", &[("adj1".into(), v)], 100.0, 100.0)[0].0.area().abs();
        assert!((wide(0.0) - 10000.0).abs() < 1.0 && wide(50000.0) < 9000.0);
        let tip = outline("wedgeRectCallout", &[("adj1".into(), 0.0), ("adj2".into(), 100000.0)], 100.0, 100.0)[0].0.bounding_box();
        assert!((tip.y1 - 150.0).abs() < 0.1);
        let half = outline("blockArc", &[], 100.0, 100.0)[0].0.bounding_box();
        assert!((half.y1 - 50.0).abs() < 0.5 && (half.width() - 100.0).abs() < 0.5, "{half:?}");
    }
}
