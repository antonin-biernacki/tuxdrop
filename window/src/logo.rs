//! TuxDrop's logo, which lights up from its dot outwards while something
//! is under way: the near arcs, then the far ones, then both go dim again.

use adw::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

/// How long a round takes. The top bar's icon follows the same rhythm.
const ROUND: Duration = Duration::from_millis(1400);

/// When the arcs light up and go dim, as parts of a round.
const NEAR_LIGHTS: (f64, f64) = (0.10, 0.32);
const FAR_LIGHTS: (f64, f64) = (0.35, 0.57);
const DIMS: (f64, f64) = (0.68, 0.93);

/// How much of dim arcs shows.
const DIM: f64 = 0.25;

/// The side of the grid the logo is drawn on.
pub const GRID: f32 = 16.0;

/// `data/icons/tuxdrop-symbolic.svg`, in its three parts.
pub const DOT: &str = "M8 6a2 2 0 1 1 0 4 2 2 0 0 1 0-4Z";
pub const NEAR: &str = "M8 3.2A4.8 4.8 0 0 1 12.8 8 .8.8 0 0 1 11.2 8 3.2 3.2 0 0 0 8 4.8a.8.8 0 0 1 0-1.6Z \
                    M8 12.8A4.8 4.8 0 0 1 3.2 8a.8.8 0 0 1 1.6 0A3.2 3.2 0 0 0 8 11.2a.8.8 0 0 1 0 1.6Z";
const FAR: &str = "M8 .2A7.8 7.8 0 0 1 15.8 8a.8.8 0 0 1-1.6 0A6.2 6.2 0 0 0 8 1.8a.8.8 0 0 1 0-1.6Z \
                   M8 15.8A7.8 7.8 0 0 1 .2 8a.8.8 0 0 1 1.6 0A6.2 6.2 0 0 0 8 14.2a.8.8 0 0 1 0 1.6Z";

/// How far `at` is between the two times, eased at both ends.
pub fn ease(at: f64, (from, to): (f64, f64)) -> f64 {
    let t = ((at - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of the near and far arcs shows, `at` a part of a round.
fn opacities(at: f64) -> (f64, f64) {
    let dims = 1.0 - ease(at, DIMS);
    let arcs = |lights| DIM + (1.0 - DIM) * ease(at, lights) * dims;
    (arcs(NEAR_LIGHTS), arcs(FAR_LIGHTS))
}

/// Draws on the grid, scaled to `width` and `height`, in the foreground
/// color, the first of `colors`.
pub fn on_grid(
    snapshot: &gdk::Snapshot,
    width: f64,
    height: f64,
    colors: &[gdk::RGBA],
    draw: impl FnOnce(&gtk::Snapshot, &gdk::RGBA),
) {
    let Some(snapshot) = snapshot.downcast_ref::<gtk::Snapshot>() else {
        return;
    };
    let side = width.min(height);
    snapshot.save();
    #[allow(clippy::cast_possible_truncation)]
    {
        snapshot.translate(&graphene::Point::new(
            ((width - side) / 2.0) as f32,
            ((height - side) / 2.0) as f32,
        ));
        let scale = side as f32 / GRID;
        snapshot.scale(scale, scale);
    }
    draw(snapshot, colors.first().unwrap_or(&gdk::RGBA::BLACK));
    snapshot.restore();
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Logo {
        /// Where the round is, from 0 to 1. `None` while still.
        pub at: Cell<Option<f64>>,
        paths: RefCell<Vec<gsk::Path>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Logo {
        const NAME: &'static str = "TuxDropLogo";
        type Type = super::Logo;
        type Interfaces = (gdk::Paintable, gtk::SymbolicPaintable);
    }

    impl ObjectImpl for Logo {
        fn constructed(&self) {
            self.parent_constructed();
            *self.paths.borrow_mut() = [DOT, NEAR, FAR]
                .into_iter()
                .filter_map(|path| gsk::Path::parse(path).ok())
                .collect();
        }
    }

    impl PaintableImpl for Logo {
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

    impl SymbolicPaintableImpl for Logo {
        fn snapshot_symbolic(
            &self,
            snapshot: &gdk::Snapshot,
            width: f64,
            height: f64,
            colors: &[gdk::RGBA],
        ) {
            let (near, far) = self.at.get().map_or((1.0, 1.0), opacities);
            on_grid(snapshot, width, height, colors, |snapshot, color| {
                for (path, shown) in self.paths.borrow().iter().zip([1.0, near, far]) {
                    #[allow(clippy::cast_possible_truncation)]
                    let color = color.with_alpha(color.alpha() * shown as f32);
                    snapshot.append_fill(path, gsk::FillRule::Winding, &color);
                }
            });
        }
    }
}

glib::wrapper! {
    pub struct Logo(ObjectSubclass<imp::Logo>)
        @implements gdk::Paintable, gtk::SymbolicPaintable;
}

impl Logo {
    /// A logo to show in `widget`, animated while `widget` is on screen.
    /// It stays still when GNOME's animations are turned off or reduced.
    pub fn animated_in(widget: &impl IsA<gtk::Widget>) -> Logo {
        let logo: Logo = glib::Object::new();
        let tick: Rc<RefCell<Option<gtk::TickCallbackId>>> = Rc::default();
        {
            let (logo, tick) = (logo.clone(), tick.clone());
            widget.connect_map(move |widget| {
                let logo = logo.clone();
                let started = Cell::new(None);
                let id = widget.add_tick_callback(move |widget, clock| {
                    let now = clock.frame_time();
                    if started.get().is_none() {
                        started.set(Some(now));
                    }
                    let at = moves(widget.upcast_ref())
                        .then(|| part_of_round(now - started.get().unwrap_or(now)));
                    if logo.imp().at.replace(at) != at {
                        logo.invalidate_contents();
                    }
                    glib::ControlFlow::Continue
                });
                if let Some(old) = tick.borrow_mut().replace(id) {
                    old.remove();
                }
            });
        }
        widget.connect_unmap(move |_| {
            if let Some(id) = tick.borrow_mut().take() {
                id.remove();
            }
        });
        logo
    }
}

/// Whether animations are wanted: turned on, and not reduced, which GNOME 51
/// sets apart. GTK knows the latter since 4.22 only.
pub fn moves(widget: &gtk::Widget) -> bool {
    let settings = widget.settings();
    let reduced = settings
        .find_property("gtk-interface-reduced-motion")
        .and_then(|_| {
            let value = settings.property_value("gtk-interface-reduced-motion");
            glib::EnumValue::from_value(&value).map(|(_, value)| value.nick() == "reduce")
        })
        .unwrap_or(false);
    adw::is_animations_enabled(widget) && !reduced
}

/// Where a round is after `elapsed` microseconds, from 0 to 1.
#[allow(clippy::cast_precision_loss)]
fn part_of_round(elapsed: i64) -> f64 {
    let round = ROUND.as_micros() as f64;
    (elapsed.max(0) as f64 % round) / round
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_arcs_light_up_first() {
        assert_eq!(opacities(0.0), (DIM, DIM));
        assert_eq!(opacities(0.33), (1.0, DIM));
        assert_eq!(opacities(0.6), (1.0, 1.0));
        assert_eq!(opacities(1.0), (DIM, DIM));
    }

    #[test]
    fn paths_are_valid() {
        for path in [DOT, NEAR, FAR] {
            assert!(gsk::Path::parse(path).is_ok(), "{path}");
        }
    }

    #[test]
    fn rounds_repeat() {
        assert_eq!(part_of_round(0), 0.0);
        assert_eq!(part_of_round(700_000), 0.5);
        assert_eq!(part_of_round(2_100_000), 0.5);
    }
}
