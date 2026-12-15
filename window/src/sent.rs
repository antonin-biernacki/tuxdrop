//! What ends a sending: the logo's far arcs join into a circle, the rest of
//! it goes away, and a check mark is drawn. It follows the animated logo
//! shown until then, in the same place and color.

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};
use std::cell::Cell;

use crate::logo::{self, DOT, NEAR};

/// When each part moves, in seconds. The page still fades in at first.
const CIRCLE: (f64, f64) = (0.36, 0.83);
const CENTER: (f64, f64) = (0.36, 0.72);
const CHECK: (f64, f64) = (0.74, 1.12);

/// How small the logo's center gets while it goes away.
const SMALL: f64 = 0.4;

/// The logo's far arcs, from where each starts to where the other does.
const HALVES: [&str; 2] = ["M8 1A7 7 0 0 1 8 15", "M8 15A7 7 0 0 1 8 1"];
const MARK: &str = "M4.9 8.3L7.1 10.5L11.3 5.8";

/// As thick as the logo's arcs.
const LINE: f32 = 1.6;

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
    pub struct Sent {
        /// Seconds since the start. `None` once drawn.
        pub at: Cell<Option<f64>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Sent {
        const NAME: &'static str = "TuxDropSent";
        type Type = super::Sent;
        type Interfaces = (gdk::Paintable, gtk::SymbolicPaintable);
    }

    impl ObjectImpl for Sent {}

    impl PaintableImpl for Sent {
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

    impl SymbolicPaintableImpl for Sent {
        fn snapshot_symbolic(
            &self,
            snapshot: &gdk::Snapshot,
            width: f64,
            height: f64,
            colors: &[gdk::RGBA],
        ) {
            let at = self.at.get().unwrap_or(f64::INFINITY);
            logo::on_grid(snapshot, width, height, colors, |snapshot, color| {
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
                if at > CHECK.0 {
                    draw(MARK, logo::ease(at, CHECK));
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
    pub struct Sent(ObjectSubclass<imp::Sent>)
        @implements gdk::Paintable, gtk::SymbolicPaintable;
}

impl Sent {
    /// To show in `widget`, which plays it once. It is drawn at once when
    /// GNOME's animations are turned off or reduced.
    pub fn played_in(widget: &impl IsA<gtk::Widget>) -> Sent {
        let sent: Sent = glib::Object::new();
        if !logo::moves(widget.upcast_ref()) {
            return sent;
        }
        sent.imp().at.set(Some(0.0));
        let started = Cell::new(None);
        let playing = sent.downgrade();
        widget.add_tick_callback(move |_, clock| {
            // Another sending may have ended meanwhile.
            let Some(sent) = playing.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let now = clock.frame_time();
            let start = started.get().unwrap_or(now);
            started.set(Some(start));
            #[allow(clippy::cast_precision_loss)]
            let at = (now - start) as f64 / 1_000_000.0;
            let done = at >= CHECK.1;
            sent.imp().at.set((!done).then_some(at));
            sent.invalidate_contents();
            if done {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        sent
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_drawn_from_their_start() {
        for path in [HALVES[0], HALVES[1], MARK] {
            let path = gsk::Path::parse(path).unwrap();
            let whole = gsk::PathMeasure::new(&path).length();
            let half = gsk::PathMeasure::new(&start_of(&path, 0.5)).length();
            assert!((half - whole / 2.0).abs() < 0.05, "{half} of {whole}");
        }
    }
}
