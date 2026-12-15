//! Keeps the logo in the same place from one page to the next, whatever is
//! below it, so that its animations follow each other: a status page alone
//! centers the whole.

use adw::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, graphene, gsk};

/// The height kept in the middle of the window: about that of the tallest
/// pages.
const HEIGHT: i32 = 350;

/// Where a page of `page` pixels starts in `available` ones. One too tall
/// goes up as much as it needs to fit.
fn top(page: i32, available: i32) -> i32 {
    ((available - HEIGHT) / 2).min(available - page).max(0)
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Steady;

    #[glib::object_subclass]
    impl ObjectSubclass for Steady {
        const NAME: &'static str = "TuxDropSteady";
        type Type = super::Steady;
        type ParentType = gtk::LayoutManager;
    }

    impl ObjectImpl for Steady {}

    impl LayoutManagerImpl for Steady {
        fn request_mode(&self, _: &gtk::Widget) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(
            &self,
            holder: &gtk::Widget,
            orientation: gtk::Orientation,
            for_size: i32,
        ) -> (i32, i32, i32, i32) {
            let (minimum, natural) = holder.first_child().map_or((0, 0), |page| {
                let (minimum, natural, _, _) = page.measure(orientation, for_size);
                (minimum, natural)
            });
            (minimum, natural, -1, -1)
        }

        fn allocate(&self, holder: &gtk::Widget, width: i32, height: i32, _: i32) {
            let Some(page) = holder.first_child() else {
                return;
            };
            let (_, natural, _, _) = page.measure(gtk::Orientation::Vertical, width);
            #[allow(clippy::cast_precision_loss)]
            let start = graphene::Point::new(0.0, top(natural, height) as f32);
            let place = gsk::Transform::new().translate(&start);
            page.allocate(width, natural.min(height), -1, Some(place));
        }
    }
}

glib::wrapper! {
    pub struct Steady(ObjectSubclass<imp::Steady>)
        @extends gtk::LayoutManager;
}

/// Holds `page`, a page with a logo.
pub fn steady(page: &adw::StatusPage) -> gtk::Box {
    let holder = gtk::Box::default();
    holder.append(page);
    holder.set_layout_manager(Some(glib::Object::new::<Steady>()));
    holder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_start_at_the_same_place() {
        assert_eq!(top(200, 470), 60);
        assert_eq!(top(350, 470), 60);
        // Too tall: up, then scrolled.
        assert_eq!(top(440, 470), 30);
        assert_eq!(top(600, 470), 0);
        assert_eq!(top(200, 300), 0);
    }
}
