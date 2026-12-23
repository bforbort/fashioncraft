//! Numbers typed beside the pointer while drawing on the 2D board. With the Pen or an internal
//! line under way, or the Rectangle tool, `Tab` opens a small pill by the cursor: length and
//! angle for the next point, or width and height for a rectangle. `Tab` locks the field typed
//! in and moves to the other one, `Enter` places the point (or makes the rectangle as one
//! edit, one undo step) and `Esc` closes the pill and keeps the tool. Fields left alone follow
//! the pointer. Millimetres and degrees in the pill, metres in the model.
//!
//! With the Edit tool, `Tab` over a boundary's insert marker opens a one-field pill instead:
//! the distance along that boundary, from its end nearer the pointer, where `Enter` inserts
//! a point.
use glam::DVec2;

/// What the pill asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HudMode {
    /// Length (mm) and angle (degrees, counter-clockwise from the right, as on paper) from
    /// the last point.
    LenAngle,
    /// Width and height (mm) from the anchor corner.
    Size,
    /// Distance (mm) along a boundary from one of its ends.
    EdgeDistance,
}

/// The boundary an `EdgeDistance` pill inserts a point on.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct EdgeTarget {
    pub panel: String,
    pub edge: String,
    /// The boundary in board coordinates (metres), from its first endpoint.
    pub path: Vec<DVec2>,
    /// Distances run from the boundary's last endpoint rather than its first.
    pub from_end: bool,
}

impl EdgeTarget {
    /// Arclength of the boundary, metres.
    pub(super) fn length(&self) -> f64 {
        self.path.windows(2).map(|p| p[0].distance(p[1])).sum()
    }

    /// The end distances are measured from.
    pub(super) fn origin(&self) -> DVec2 {
        let end = if self.from_end {
            self.path.last()
        } else {
            self.path.first()
        };
        end.copied().unwrap_or_default()
    }

    /// Distance from the measuring end to the pointer's nearest projection, metres.
    pub(super) fn distance_to(&self, pointer: DVec2) -> f64 {
        let mut best = f64::INFINITY;
        let mut at = 0.;
        let mut along = 0.;
        for pair in self.path.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let d = b - a;
            let length = d.length();
            let t = if length > 0. {
                ((pointer - a).dot(d) / (length * length)).clamp(0., 1.)
            } else {
                0.
            };
            let distance = pointer.distance(a + d * t);
            if distance < best {
                best = distance;
                at = along + length * t;
            }
            along += length;
        }
        if self.from_end { along - at } else { at }
    }

    /// Arclength from the boundary's first endpoint for a distance from the measuring end.
    pub(super) fn at_m(&self, distance: f64) -> f64 {
        if self.from_end {
            self.length() - distance
        } else {
            distance
        }
    }

    /// The board point at a distance from the measuring end.
    pub(super) fn point(&self, distance: f64) -> DVec2 {
        let length = self.length();
        if length <= 0. {
            return self.origin();
        }
        fashioncraft::garment::curves::arclength_point(&self.path, self.at_m(distance) / length)
    }
}

/// One field of the pill.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct HudField {
    pub text: String,
    /// Locked with `Tab`: the pointer no longer changes it.
    pub locked: bool,
    /// Typed in: it no longer follows the pointer either.
    pub edited: bool,
}

impl HudField {
    fn value(&self) -> Option<f64> {
        parse_number(&self.text)
    }

    /// Whether the typed value overrides the pointer.
    fn fixed(&self) -> bool {
        self.locked || self.edited
    }
}

/// A number as typed, with a decimal point or a decimal comma.
pub(super) fn parse_number(text: &str) -> Option<f64> {
    let cleaned: String = text
        .trim()
        .trim_end_matches("mm")
        .trim_end_matches('°')
        .trim()
        .replace(',', ".");
    cleaned.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// What a key did to the pill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HudEvent {
    None,
    Commit,
    Cancel,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct CursorNumericHud {
    pub mode: HudMode,
    pub fields: [HudField; 2],
    /// The field being typed in.
    pub focus: usize,
    /// Where it measures from: the last point, or the rectangle's first corner (metres).
    pub anchor: DVec2,
    /// Why the last Enter was refused.
    pub error: Option<&'static str>,
    /// The boundary of an `EdgeDistance` pill.
    pub edge: Option<EdgeTarget>,
}

impl CursorNumericHud {
    pub(super) fn open(mode: HudMode, anchor: DVec2, pointer: DVec2) -> Self {
        let mut hud = Self {
            mode,
            fields: Default::default(),
            focus: 0,
            anchor,
            error: None,
            edge: None,
        };
        hud.follow(pointer);
        hud
    }

    /// An `EdgeDistance` pill measuring along `edge` from its measuring end.
    pub(super) fn open_on_edge(edge: EdgeTarget, pointer: DVec2) -> Self {
        let mut hud = Self {
            mode: HudMode::EdgeDistance,
            fields: Default::default(),
            focus: 0,
            anchor: edge.origin(),
            error: None,
            edge: Some(edge),
        };
        hud.follow(pointer);
        hud
    }

    /// How many fields the pill shows.
    pub(super) fn field_count(&self) -> usize {
        match self.mode {
            HudMode::EdgeDistance => 1,
            HudMode::LenAngle | HudMode::Size => 2,
        }
    }

    /// The pointer's values, field by field: (mm, degrees), (mm, mm) or (mm, unused).
    pub(super) fn live(&self, pointer: DVec2) -> [f64; 2] {
        let d = pointer - self.anchor;
        match self.mode {
            HudMode::LenAngle => [d.length() * 1000., (-d.y).atan2(d.x).to_degrees()],
            HudMode::Size => [d.x * 1000., d.y * 1000.],
            HudMode::EdgeDistance => [
                self.edge
                    .as_ref()
                    .map_or(0., |edge| edge.distance_to(pointer) * 1000.),
                0.,
            ],
        }
    }

    /// Fields neither locked nor typed in show the pointer's values.
    pub(super) fn follow(&mut self, pointer: DVec2) {
        let live = self.live(pointer);
        for (field, value) in self.fields.iter_mut().zip(live) {
            if !field.fixed() {
                // `+ 0.` turns a negative zero into zero: never "-0.0".
                field.text = format!("{:.1}", value + 0.);
            }
        }
    }

    /// The values the next Enter uses: typed ones where fixed, the pointer's elsewhere.
    pub(super) fn values(&self, pointer: DVec2) -> [Option<f64>; 2] {
        let live = self.live(pointer);
        [0, 1].map(|k| {
            if self.fields[k].fixed() {
                self.fields[k].value()
            } else {
                Some(live[k])
            }
        })
    }

    /// The point the pill places (LenAngle), metres; None when a value is unreadable or the
    /// length is not positive.
    pub(super) fn resolve_point(&self, pointer: DVec2) -> Option<DVec2> {
        let [Some(length_mm), Some(degrees)] = self.values(pointer) else {
            return None;
        };
        if length_mm <= 0. {
            return None;
        }
        let a = degrees.to_radians();
        Some(self.anchor + DVec2::new(a.cos(), -a.sin()) * (length_mm / 1000.))
    }

    /// The rectangle's corners (Size), metres, from the anchor; None when a side is under a
    /// millimetre or unreadable.
    pub(super) fn resolve_rectangle(&self, pointer: DVec2) -> Option<[DVec2; 4]> {
        let [Some(w), Some(h)] = self.values(pointer) else {
            return None;
        };
        if w.abs() < 1. || h.abs() < 1. {
            return None;
        }
        let other = self.anchor + DVec2::new(w, h) / 1000.;
        let lo = self.anchor.min(other);
        let hi = self.anchor.max(other);
        Some([lo, DVec2::new(hi.x, lo.y), hi, DVec2::new(lo.x, hi.y)])
    }

    /// The insertion (EdgeDistance): the distance from the measuring end, metres; None when
    /// unreadable or not at least 0.1 mm away from both ends.
    pub(super) fn resolve_edge_distance(&self, pointer: DVec2) -> Option<f64> {
        let edge = self.edge.as_ref()?;
        let distance = self.values(pointer)[0]? / 1000.;
        (distance > 1e-4 && distance < edge.length() - 1e-4).then_some(distance)
    }

    /// The field typed into this frame.
    pub(super) fn typed(&mut self, k: usize) {
        self.fields[k].edited = true;
        self.error = None;
    }

    /// Tab: lock the field (when it reads as a number) and move to the other one.
    pub(super) fn tab(&mut self) {
        let field = &mut self.fields[self.focus];
        if field.value().is_some() {
            field.locked = true;
        }
        if self.field_count() == 2 {
            self.focus = 1 - self.focus;
        }
    }

    /// Keys pressed this frame, in order: Tab, Enter or Escape.
    pub(super) fn on_keys(&mut self, tab: bool, enter: bool, escape: bool) -> HudEvent {
        if escape {
            return HudEvent::Cancel;
        }
        if tab {
            self.tab();
        }
        if enter {
            return HudEvent::Commit;
        }
        HudEvent::None
    }

    /// The two fields' names.
    pub(super) fn labels(&self) -> [&'static str; 2] {
        match self.mode {
            HudMode::LenAngle => ["L", "θ"],
            HudMode::Size => ["W", "H"],
            HudMode::EdgeDistance => ["D", ""],
        }
    }

    pub(super) fn units(&self) -> [&'static str; 2] {
        match self.mode {
            HudMode::LenAngle => ["mm", "°"],
            HudMode::Size => ["mm", "mm"],
            HudMode::EdgeDistance => ["mm", ""],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Typed length and angle place the point exactly, to a tenth of a millimetre, whatever
    /// the pointer does; Tab locks and advances; Esc cancels.
    #[test]
    fn cursor_numeric_hud_places_typed_points_exactly() {
        let anchor = DVec2::new(0.1, 0.2);
        let mut hud = CursorNumericHud::open(HudMode::LenAngle, anchor, anchor + DVec2::X * 0.05);
        assert_eq!(hud.fields[0].text, "50.0");
        assert_eq!(hud.fields[1].text, "0.0");
        hud.fields[0].text = "145".into();
        hud.typed(0);
        assert_eq!(hud.on_keys(true, false, false), HudEvent::None);
        assert!(hud.fields[0].locked && hud.focus == 1);
        hud.fields[1].text = "90,0".into();
        hud.typed(1);
        // The pointer wanders; the typed values hold.
        let wander = DVec2::new(0.4, 0.9);
        hud.follow(wander);
        assert_eq!(hud.fields[0].text, "145");
        assert_eq!(hud.on_keys(false, true, false), HudEvent::Commit);
        let p = hud.resolve_point(wander).unwrap();
        // 90° is up on the board (y grows downwards).
        assert!(
            (p.x - 0.1).abs() < 1e-7 && (p.y - (0.2 - 0.145)).abs() < 1e-7,
            "{p:?}"
        );
        assert!(((p - anchor).length() * 1000. - 145.).abs() < 0.1);
        assert_eq!(hud.on_keys(false, false, true), HudEvent::Cancel);
    }

    /// An untouched field follows the pointer; an unreadable or empty length is refused.
    #[test]
    fn cursor_numeric_hud_follows_the_pointer_and_refuses_bad_values() {
        let mut hud = CursorNumericHud::open(HudMode::LenAngle, DVec2::ZERO, DVec2::X * 0.01);
        hud.fields[1].text = "45".into();
        hud.typed(1);
        let p = hud.resolve_point(DVec2::new(0.02, 0.)).unwrap();
        assert!((p.length() - 0.02).abs() < 1e-9);
        assert!((p.x - p.y.abs()).abs() < 1e-9 && p.y < 0.);
        hud.fields[0].text = "abc".into();
        hud.typed(0);
        assert!(hud.resolve_point(DVec2::X).is_none());
        hud.fields[0].text = "0".into();
        assert!(hud.resolve_point(DVec2::X).is_none());
        assert_eq!(parse_number(" 12,5 mm"), Some(12.5));
        assert_eq!(parse_number("NaN"), None);
    }

    /// A typed width and height make the rectangle from its first corner, either way round.
    #[test]
    fn cursor_numeric_hud_sizes_rectangles() {
        let anchor = DVec2::new(1., 1.);
        let mut hud = CursorNumericHud::open(HudMode::Size, anchor, anchor);
        assert!(
            hud.resolve_rectangle(anchor).is_none(),
            "an empty rectangle is refused"
        );
        hud.fields[0].text = "480".into();
        hud.typed(0);
        hud.tab();
        hud.fields[1].text = "-640".into();
        hud.typed(1);
        let [lo, _, hi, _] = hud.resolve_rectangle(anchor).unwrap();
        assert!((hi.x - lo.x - 0.48).abs() < 1e-9 && (hi.y - lo.y - 0.64).abs() < 1e-9);
        assert!((lo.y - 0.36).abs() < 1e-9 && (hi.x - 1.48).abs() < 1e-9);
        assert_eq!(hud.labels(), ["W", "H"]);
    }

    /// Edge distances follow the boundary's arclength from the measuring end, and only
    /// distances strictly inside the boundary insert a point.
    #[test]
    fn cursor_numeric_hud_measures_along_an_edge() {
        let edge = EdgeTarget {
            panel: "p".into(),
            edge: "edge_1".into(),
            path: vec![DVec2::ZERO, DVec2::new(0.03, 0.), DVec2::new(0.03, 0.04)],
            from_end: true,
        };
        assert!((edge.length() - 0.07).abs() < 1e-12);
        assert_eq!(edge.origin(), DVec2::new(0.03, 0.04));
        // The pointer beside the first leg projects 10 mm from the first endpoint.
        let pointer = DVec2::new(0.01, 0.005);
        assert!((edge.distance_to(pointer) - 0.06).abs() < 1e-12);
        let mut hud = CursorNumericHud::open_on_edge(edge, pointer);
        assert_eq!(hud.field_count(), 1);
        assert_eq!(hud.fields[0].text, "60.0");
        hud.fields[0].text = "25".into();
        hud.typed(0);
        hud.tab();
        assert!(
            hud.fields[0].locked && hud.focus == 0,
            "one field: Tab stays"
        );
        let distance = hud.resolve_edge_distance(pointer).unwrap();
        let edge = hud.edge.as_ref().unwrap();
        assert!((edge.at_m(distance) - 0.045).abs() < 1e-12);
        assert!((edge.point(distance) - DVec2::new(0.03, 0.015)).length() < 1e-12);
        for refused in ["0", "70", "-5", "x"] {
            hud.fields[0].text = refused.into();
            assert!(hud.resolve_edge_distance(pointer).is_none(), "{refused}");
        }
    }
}
