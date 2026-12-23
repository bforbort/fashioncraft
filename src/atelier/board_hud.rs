//! Numbers typed beside the pointer while drawing on the 2D board. With the Pen or an internal
//! line under way, or the Rectangle tool, `Tab` opens a small pill by the cursor: length and
//! angle for the next point, or width and height for a rectangle. `Tab` locks the field typed
//! in and moves to the other one, `Enter` places the point (or makes the rectangle as one
//! edit, one undo step) and `Esc` closes the pill and keeps the tool. Fields left alone follow
//! the pointer. Millimetres and degrees in the pill, metres in the model.
use glam::DVec2;

/// What the pill asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HudMode {
    /// Length (mm) and angle (degrees, counter-clockwise from the right, as on paper) from
    /// the last point.
    LenAngle,
    /// Width and height (mm) from the anchor corner.
    Size,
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
}

impl CursorNumericHud {
    pub(super) fn open(mode: HudMode, anchor: DVec2, pointer: DVec2) -> Self {
        let mut hud = Self {
            mode,
            fields: Default::default(),
            focus: 0,
            anchor,
            error: None,
        };
        hud.follow(pointer);
        hud
    }

    /// The pointer's values, field by field: (mm, degrees) or (mm, mm).
    pub(super) fn live(&self, pointer: DVec2) -> [f64; 2] {
        let d = pointer - self.anchor;
        match self.mode {
            HudMode::LenAngle => [d.length() * 1000., (-d.y).atan2(d.x).to_degrees()],
            HudMode::Size => [d.x * 1000., d.y * 1000.],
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
        self.focus = 1 - self.focus;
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
        }
    }

    pub(super) fn units(&self) -> [&'static str; 2] {
        match self.mode {
            HudMode::LenAngle => ["mm", "°"],
            HudMode::Size => ["mm", "mm"],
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
}
