//! What ends a sending, well or not: the logo's far arcs join into a circle,
//! the rest of it goes away, and a sign is drawn. It follows the animated
//! logo shown until then, in the same place, and takes the theme's color for
//! success or error meanwhile.

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};
use std::cell::Cell;

use crate::logo::{self, DOT, NEAR};

/// When each part moves, in seconds. The page still fades in at first.
const CIRCLE: (f64, f64) = (0.36, 0.83);
const CENTER: (f64, f64) = (0.36, 0.72);
const SIGN: (f64, f64) = (0.74, 1.12);

/// How small the logo's center gets while it goes away.
const SMALL: f64 = 0.4;

/// The logo's far arcs, from where each starts to where the other does.
const HALVES: [&str; 2] = ["M8 1A7 7 0 0 1 8 15", "M8 15A7 7 0 0 1 8 1"];

/// As thick as the logo's arcs.
const LINE: f32 = 1.6;

/// How a sending ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sign {
    /// A check mark.
    #[default]
    Sent,
    /// A cross.
    Declined,
    /// A bar.
    Cancelled,
    /// An exclamation mark.
    Problem,
}

impl Sign {
    /// Its lines, drawn one after the other in equal times.
    fn lines(self) -> &'static [&'static str] {
        match self {
            Sign::Sent => &["M4.9 8.3L7.1 10.5L11.3 5.8"],
            Sign::Declined => &["M5.6 5.6L10.4 10.4", "M10.4 5.6L5.6 10.4"],
            Sign::Cancelled => &["M5 8H11"],
            // The dot is a line too short to see, with round ends.
            Sign::Problem => &["M8 4.5V8.7", "M8 11.4V11.41"],
        }
    }

    /// Its color among the theme's symbolic colors (foreground, error,
    /// warning, success), if not the logo's.
    fn color(self, colors: &[gdk::RGBA]) -> Option<&gdk::RGBA> {
        match self {
            Sign::Sent => colors.get(3),
            Sign::Declined | Sign::Problem => colors.get(1),
            Sign::Cancelled => None,
        }
    }
}

/// `from`, then `to` as `part` goes from 0 to 1.
#[allow(clippy::cast_possible_truncation)]
fn mix(from: &gdk::RGBA, to: &gdk::RGBA, part: f64) -> gdk::RGBA {
    let part = part.clamp(0.0, 1.0) as f32;
    let between = |a: f32, b: f32| a + (b - a) * part;
    gdk::RGBA::new(
        between(from.red(), to.red()),
        between(from.green(), to.green()),
        between(from.blue(), to.blue()),
        between(from.alpha(), to.alpha()),
    )
}

/// When the line `index` of `count` is drawn.
#[allow(clippy::cast_precision_loss)]
fn turn(index: usize, count: usize) -> (f64, f64) {
    let each = (SIGN.1 - SIGN.0) / count as f64;
    let from = SIGN.0 + each * index as f64;
    (from, from + each)
}

/// The start of `path`, up to the part `shown` of its length.
fn start_of(path: &gsk::Path, shown: f64) -> gsk::Path {
    if shown >= 1.0 {
        return path.clone();
    }
    let measure = gsk::PathMeasure::new(path);
    let builder = gsk::PathBuilder::new();
    #[allow(clippy::cast_possible_truncation)]
    let length = measure.length() * shown as f32;
    if let (Some(from), Some(to)) = (path.start_point(), measure.point(length)) {
        builder.add_segment(path, &from, &to);
    }
    builder.to_path()
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Ending {
        pub sign: Cell<Sign>,
        /// Seconds since the start. `None` once drawn.
        pub at: Cell<Option<f64>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Ending {
        const NAME: &'static str = "TuxDropEnding";
        type Type = super::Ending;
        type Interfaces = (gdk::Paintable, gtk::SymbolicPaintable);
    }

    impl ObjectImpl for Ending {}

    impl PaintableImpl for Ending {
        fn flags(&self) -> gdk::PaintableFlags {
            gdk::PaintableFlags::STATIC_SIZE
        }

        fn intrinsic_aspect_ratio(&self) -> f64 {
            1.0
        }

        fn snapshot(&self, snapshot: &gdk::Snapshot, width: f64, height: f64) {
            self.snapshot_symbolic(snapshot, width, height, &[gdk::RGBA::BLACK]);
        }
    }

    impl SymbolicPaintableImpl for Ending {
        fn snapshot_symbolic(
            &self,
            snapshot: &gdk::Snapshot,
            width: f64,
            height: f64,
            colors: &[gdk::RGBA],
        ) {
            let at = self.at.get().unwrap_or(f64::INFINITY);
            // From the logo's color to the theme's, while the circle closes.
            let from = colors.first().copied().unwrap_or(gdk::RGBA::BLACK);
            let color = match self.sign.get().color(colors) {
                Some(to) => mix(&from, to, logo::ease(at, CIRCLE)),
                None => from,
            };
            logo::on_grid(snapshot, width, height, &[color], |snapshot, color| {
                let line = gsk::Stroke::new(LINE);
                line.set_line_cap(gsk::LineCap::Round);
                line.set_line_join(gsk::LineJoin::Round);
                let draw = |path: &str, shown: f64| {
                    if let Ok(path) = gsk::Path::parse(path) {
                        snapshot.append_stroke(&start_of(&path, shown), &line, color);
                    }
                };
                for half in HALVES {
                    draw(half, 0.5 + 0.5 * logo::ease(at, CIRCLE));
                }
                let lines = self.sign.get().lines();
                for (index, path) in lines.iter().enumerate() {
                    let turn = turn(index, lines.len());
                    if at > turn.0 {
                        draw(path, logo::ease(at, turn));
                    }
                }
                let gone = logo::ease(at, CENTER);
                if gone < 1.0 {
                    #[allow(clippy::cast_possible_truncation)]
                    let (scale, shown) = ((1.0 - (1.0 - SMALL) * gone) as f32, 1.0 - gone as f32);
                    let middle = logo::GRID / 2.0;
                    snapshot.save();
                    snapshot.translate(&graphene::Point::new(middle, middle));
                    snapshot.scale(scale, scale);
                    snapshot.translate(&graphene::Point::new(-middle, -middle));
                    let color = color.with_alpha(color.alpha() * shown);
                    for path in [DOT, NEAR] {
                        if let Ok(path) = gsk::Path::parse(path) {
                            snapshot.append_fill(&path, gsk::FillRule::Winding, &color);
                        }
                    }
                    snapshot.restore();
                }
            });
        }
    }
}

glib::wrapper! {
    pub struct Ending(ObjectSubclass<imp::Ending>)
        @implements gdk::Paintable, gtk::SymbolicPaintable;
}

impl Ending {
    /// To show in `widget`, which plays it once. It is drawn at once when
    /// GNOME's animations are turned off or reduced.
    pub fn played_in(widget: &impl IsA<gtk::Widget>, sign: Sign) -> Ending {
        let ending: Ending = glib::Object::new();
        ending.imp().sign.set(sign);
        if !logo::moves(widget.upcast_ref()) {
            return ending;
        }
        ending.imp().at.set(Some(0.0));
        let started = Cell::new(None);
        let playing = ending.downgrade();
        widget.add_tick_callback(move |_, clock| {
            // Another sending may have ended meanwhile.
            let Some(ending) = playing.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let now = clock.frame_time();
            let start = started.get().unwrap_or(now);
            started.set(Some(start));
            #[allow(clippy::cast_precision_loss)]
            let at = (now - start) as f64 / 1_000_000.0;
            let done = at >= SIGN.1;
            ending.imp().at.set((!done).then_some(at));
            ending.invalidate_contents();
            if done {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        ending
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_drawn_from_their_start() {
        let signs = [Sign::Sent, Sign::Declined, Sign::Cancelled, Sign::Problem];
        let lines = signs.iter().flat_map(|sign| sign.lines());
        for path in HALVES.iter().chain(lines) {
            let path = gsk::Path::parse(path).unwrap();
            let whole = gsk::PathMeasure::new(&path).length();
            let half = gsk::PathMeasure::new(&start_of(&path, 0.5)).length();
            assert!((half - whole / 2.0).abs() < 0.05, "{half} of {whole}");
        }
    }

    #[test]
    fn lines_follow_each_other() {
        assert_eq!(turn(0, 1), SIGN);
        let (first, second) = (turn(0, 2), turn(1, 2));
        assert_eq!(first.0, SIGN.0);
        assert_eq!(first.1, second.0);
        assert!((second.1 - SIGN.1).abs() < 1e-9);
    }
}
