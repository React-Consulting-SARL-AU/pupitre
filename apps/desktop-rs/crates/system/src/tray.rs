/// The menu bar icon's height on macOS, and a size the Windows and Linux trays scale cleanly.
pub const TRAY_POINTS: u32 = 18;

type Point = (f64, f64);

/// The `>_` of the app icon, in the icon's own 1024 units.
const GLYPH: [(Point, Point); 3] = [
    ((300.0, 362.0), (450.0, 512.0)),
    ((450.0, 512.0), (300.0, 662.0)),
    ((555.0, 660.0), (725.0, 660.0)),
];
const STROKE_WIDTH: f64 = 84.0;
const CENTRE: f64 = 512.0;
/// How much of the icon the drawing covers: the glyph alone, with a little air around it.
const VIEW: f64 = 600.0;

fn distance_to(point: Point, (from, to): (Point, Point)) -> f64 {
    let dx = to.0 - from.0;
    let dy = to.1 - from.1;
    let along = ((point.0 - from.0) * dx + (point.1 - from.1) * dy) / (dx * dx + dy * dy);
    let t = along.clamp(0.0, 1.0);

    (point.0 - (from.0 + t * dx)).hypot(point.1 - (from.1 + t * dy))
}

/// The glyph on transparency as RGBA of grey `ink`; macOS paints a template image in the menu bar's colour.
pub fn tray_bitmap(size: u32, ink: u8) -> Vec<u8> {
    let unit = VIEW / f64::from(size);
    let origin = CENTRE - VIEW / 2.0;
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);

    for y in 0..size {
        for x in 0..size {
            let point = (
                origin + (f64::from(x) + 0.5) * unit,
                origin + (f64::from(y) + 0.5) * unit,
            );
            let nearest = GLYPH
                .iter()
                .map(|stroke| distance_to(point, *stroke))
                .fold(f64::INFINITY, f64::min);
            let coverage = (STROKE_WIDTH / 2.0 - nearest) / unit + 0.5;

            pixels.extend_from_slice(&[
                ink,
                ink,
                ink,
                (coverage.clamp(0.0, 1.0) * 255.0).round() as u8,
            ]);
        }
    }

    pixels
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayLine {
    Item {
        id: String,
        label: String,
        enabled: bool,
    },
    Separator,
}

/// Only wording moved: the items on screen take it in place, an open menu included.
pub fn same_items(shown: &[TrayLine], next: &[TrayLine]) -> bool {
    shown.len() == next.len()
        && shown.iter().zip(next).all(|pair| match pair {
            (TrayLine::Separator, TrayLine::Separator) => true,
            (
                TrayLine::Item { id, enabled, .. },
                TrayLine::Item {
                    id: next,
                    enabled: next_enabled,
                    ..
                },
            ) => id == next && enabled == next_enabled,
            _ => false,
        })
}

/// The system tray: the app words the lines (see `tray_entries`) and polls `clicked` from its timer.
pub trait Tray {
    fn show(&mut self, lines: &[TrayLine]) -> Result<(), String>;

    fn clicked(&mut self) -> Option<String>;

    /// The pointer came to the icon since the last call: its menu is about to open. Linux never says so.
    fn approached(&mut self) -> bool {
        false
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub use native::NativeTray;

#[cfg(target_os = "linux")]
pub use linux::NativeTray;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod native {
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

    use super::{TRAY_POINTS, Tray, TrayLine, same_items, tray_bitmap};

    const SCALE: u32 = 2;

    struct Shown {
        icon: TrayIcon,
        lines: Vec<TrayLine>,
        /// One per line, none for a separator.
        items: Vec<Option<MenuItem>>,
    }

    /// Built on the main thread, where GPUI runs the platform's event loop.
    pub struct NativeTray {
        title: String,
        shown: Option<Shown>,
    }

    impl NativeTray {
        pub fn new(identity: &crate::identity::AppIdentity) -> Self {
            Self {
                title: identity.name.clone(),
                shown: None,
            }
        }
    }

    fn menu_of(lines: &[TrayLine]) -> Result<(Menu, Vec<Option<MenuItem>>), String> {
        let menu = Menu::new();
        let mut items = Vec::with_capacity(lines.len());

        for line in lines {
            let (appended, item) = match line {
                TrayLine::Item { id, label, enabled } => {
                    let item = MenuItem::with_id(id.as_str(), label, *enabled, None);

                    (menu.append(&item), Some(item))
                }
                TrayLine::Separator => (menu.append(&PredefinedMenuItem::separator()), None),
            };

            appended.map_err(|error| error.to_string())?;
            items.push(item);
        }

        Ok((menu, items))
    }

    fn reword(shown: &mut Shown, lines: &[TrayLine]) {
        for (item, (before, line)) in shown.items.iter().zip(shown.lines.iter().zip(lines)) {
            if let (Some(item), TrayLine::Item { label, .. }) = (item, line)
                && before != line
            {
                item.set_text(label);
            }
        }

        shown.lines = lines.to_vec();
    }

    fn icon() -> Result<Icon, String> {
        let size = TRAY_POINTS * SCALE;
        let ink = if cfg!(target_os = "macos") { 0 } else { 255 };

        Icon::from_rgba_with_scale(tray_bitmap(size, ink), size, size, f64::from(SCALE))
            .map_err(|error| error.to_string())
    }

    impl Tray for NativeTray {
        fn show(&mut self, lines: &[TrayLine]) -> Result<(), String> {
            if let Some(shown) = self.shown.as_mut()
                && same_items(&shown.lines, lines)
            {
                reword(shown, lines);
                return Ok(());
            }

            let (menu, items) = menu_of(lines)?;

            if let Some(shown) = self.shown.as_mut() {
                shown.icon.set_menu(Some(Box::new(menu)));
                shown.items = items;
                shown.lines = lines.to_vec();
                return Ok(());
            }

            #[cfg(target_os = "macos")]
            let builder = TrayIconBuilder::new().with_icon_templated(icon()?);
            #[cfg(not(target_os = "macos"))]
            let builder = TrayIconBuilder::new().with_icon(icon()?);

            // macOS can leave a status item's tooltip on screen until the item goes; the menu opens on the name anyway.
            let builder = if cfg!(target_os = "macos") {
                builder
            } else {
                builder.with_tooltip(&self.title)
            };

            let icon = builder
                .with_menu(Box::new(menu))
                .build()
                .map_err(|error| error.to_string())?;

            self.shown = Some(Shown {
                icon,
                lines: lines.to_vec(),
                items,
            });

            Ok(())
        }

        fn clicked(&mut self) -> Option<String> {
            MenuEvent::receiver()
                .try_recv()
                .ok()
                .map(|event| event.id.0)
        }

        fn approached(&mut self) -> bool {
            TrayIconEvent::receiver()
                .try_iter()
                .filter(|event| {
                    matches!(
                        event,
                        TrayIconEvent::Enter { .. } | TrayIconEvent::Click { .. }
                    )
                })
                .count()
                > 0
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::sync::mpsc::{Receiver, Sender, channel};

    use ksni::blocking::{Handle, TrayMethods};
    use ksni::menu::StandardItem;

    use super::{TRAY_POINTS, Tray, TrayLine, tray_bitmap};

    struct Item {
        id: String,
        title: String,
        lines: Vec<TrayLine>,
        clicks: Sender<String>,
    }

    fn argb(rgba: &[u8]) -> Vec<u8> {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[3], pixel[0], pixel[1], pixel[2]])
            .collect()
    }

    impl ksni::Tray for Item {
        fn id(&self) -> String {
            self.id.clone()
        }

        fn title(&self) -> String {
            self.title.clone()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            let size = TRAY_POINTS * 2;

            vec![ksni::Icon {
                width: size as i32,
                height: size as i32,
                data: argb(&tray_bitmap(size, 255)),
            }]
        }

        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            self.lines
                .iter()
                .map(|line| match line {
                    TrayLine::Item { id, label, enabled } => {
                        let id = id.clone();

                        StandardItem {
                            label: label.replace('_', "__"),
                            enabled: *enabled,
                            activate: Box::new(move |item: &mut Self| {
                                let _ = item.clicks.send(id.clone());
                            }),
                            ..StandardItem::default()
                        }
                        .into()
                    }
                    TrayLine::Separator => ksni::MenuItem::Separator,
                })
                .collect()
        }
    }

    pub struct NativeTray {
        id: String,
        title: String,
        shown: Option<Handle<Item>>,
        clicks: (Sender<String>, Receiver<String>),
    }

    impl NativeTray {
        pub fn new(identity: &crate::identity::AppIdentity) -> Self {
            Self {
                id: identity.tray_id(),
                title: identity.name.clone(),
                shown: None,
                clicks: channel(),
            }
        }
    }

    impl Tray for NativeTray {
        fn show(&mut self, lines: &[TrayLine]) -> Result<(), String> {
            if let Some(shown) = &self.shown {
                let lines = lines.to_vec();
                shown.update(move |item| item.lines = lines);
                return Ok(());
            }

            let item = Item {
                id: self.id.clone(),
                title: self.title.clone(),
                lines: lines.to_vec(),
                clicks: self.clicks.0.clone(),
            };

            self.shown = Some(item.spawn().map_err(|error| error.to_string())?);

            Ok(())
        }

        fn clicked(&mut self) -> Option<String> {
            self.clicks.1.try_recv().ok()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(pixels: &[u8], size: u32, x: u32, y: u32) -> u8 {
        pixels[((y * size + x) * 4 + 3) as usize]
    }

    #[test]
    fn the_glyph_is_drawn_on_transparency() {
        let size = 36;
        let pixels = tray_bitmap(size, 0);

        assert_eq!(pixels.len(), (size * size * 4) as usize);
        assert_eq!(alpha(&pixels, size, 0, 0), 0);
        assert_eq!(alpha(&pixels, size, size - 1, size - 1), 0);
        assert_eq!(alpha(&pixels, size, 9, 13), 255);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[..3] == [0, 0, 0])
        );
    }

    fn item(id: &str, label: &str) -> TrayLine {
        TrayLine::Item {
            id: id.into(),
            label: label.into(),
            enabled: false,
        }
    }

    #[test]
    fn a_new_wording_keeps_the_items_and_a_new_line_does_not() {
        let shown = [item("cpu", "Processor 12%"), TrayLine::Separator];

        assert!(same_items(
            &shown,
            &[item("cpu", "Processor 34%"), TrayLine::Separator]
        ));
        assert!(!same_items(&shown, &[item("cpu", "Processor 12%")]));
        assert!(!same_items(
            &shown,
            &[item("memory", "Memory"), TrayLine::Separator]
        ));
        assert!(!same_items(
            &shown,
            &[
                TrayLine::Item {
                    id: "cpu".into(),
                    label: "Processor 12%".into(),
                    enabled: true
                },
                TrayLine::Separator
            ]
        ));
    }

    #[test]
    fn ink_only_changes_the_grey() {
        let dark = tray_bitmap(18, 0);
        let light = tray_bitmap(18, 255);

        assert!(
            dark.as_chunks::<4>()
                .0
                .iter()
                .zip(light.as_chunks::<4>().0)
                .all(|(d, l)| d[3] == l[3] && l[..3] == [255, 255, 255])
        );
    }
}
