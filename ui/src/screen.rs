//! How large things are drawn: `sunday-ui screen <file>`, which runs before Cage and writes the
//! scale and the mouse pointer's size for it and everything in it (docs/decisions.md D47).
//!
//! The scale comes from how close together the screen's pixels are, and from how far away one
//! sits: a computer's own panel is nearer than a monitor. A television, or a screen that doesn't
//! say how large it is, goes by its height in pixels.

use std::fs;
use std::path::Path;

/// The pixels per inch at which a computer's own panel is drawn 1:1. The Framework 13's has 201,
/// which makes its 1.5, for which Sunday's screens are designed.
const PANEL: f32 = 134.0;
/// The same for a monitor on a desk.
const MONITOR: f32 = 110.0;
/// From this width (mm) on it's a television, watched from across the room.
const TELEVISION: u32 = 900;
/// Sunday's screens need this much room, in logical pixels.
const ROOM: (f32, f32) = (1280.0, 720.0);
/// The mouse pointer at a scale of 1
const POINTER: f32 = 24.0;

#[derive(Debug, Clone, PartialEq)]
struct Screen {
    /// "eDP-1"
    name: String,
    pixels: (u32, u32),
    /// Its picture's size, if it says
    millimetres: Option<(u32, u32)>,
}

impl Screen {
    /// Whether it's the computer's own, by the kinds of connector the kernel names.
    fn internal(&self) -> bool {
        ["eDP", "LVDS", "DSI"].iter().any(|kind| self.name.starts_with(kind))
    }

    /// In quarters, and never so large that Sunday's screens don't fit.
    fn scale(&self) -> f32 {
        let (width, height) = (self.pixels.0 as f32, self.pixels.1 as f32);
        let wanted = match self.millimetres {
            Some((across, _)) if across < TELEVISION => {
                let per_inch = width / (across as f32 / 25.4);
                per_inch / if self.internal() { PANEL } else { MONITOR }
            }
            _ => height / 1080.0,
        };
        let fits = (width / ROOM.0).min(height / ROOM.1);
        let quarters = (wanted * 4.0).round().min((fits * 4.0).floor());
        (quarters / 4.0).max(1.0)
    }
}

/// Writes the environment for Cage into `file`.
pub fn run(file: &Path) {
    let screens = connected(Path::new("/sys/class/drm")).unwrap_or_else(|why| panic!("{why}"));
    let scale = scale(&screens);
    log::info!("scale {scale} for {screens:?}");
    fs::write(file, environment(scale)).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
}

fn environment(scale: f32) -> String {
    format!("SUNDAY_UI_SCALE={scale}\nXCURSOR_SIZE={}\n", (POINTER * scale).round())
}

/// One scale for all: that of the computer's own screen, or else the smallest, with which
/// Sunday's screens fit on each. 1 while none is connected.
fn scale(screens: &[Screen]) -> f32 {
    match screens.iter().find(|screen| screen.internal()) {
        Some(own) => own.scale(),
        None => screens.iter().map(Screen::scale).reduce(f32::min).unwrap_or(1.0),
    }
}

/// The screens that are connected, from /sys/class/drm.
fn connected(drm: &Path) -> Result<Vec<Screen>, String> {
    let read = |path: &Path| fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()));
    let mut screens = Vec::new();
    for entry in fs::read_dir(drm).map_err(|e| format!("{}: {e}", drm.display()))? {
        let entry = entry.map_err(|e| format!("{}: {e}", drm.display()))?;
        // "card1-eDP-1"; "card1" and "renderD128" are no connectors.
        let connector = entry.file_name().to_string_lossy().into_owned();
        let Some((_, name)) = connector.strip_prefix("card").and_then(|rest| rest.split_once('-')) else { continue };
        let folder = entry.path();
        if read(&folder.join("status"))?.trim() != "connected" {
            continue;
        }
        let edid = fs::read(folder.join("edid")).map_err(|e| format!("{}: {e}", folder.join("edid").display()))?;
        let (pixels, millimetres) = match described(&edid) {
            Some(described) => described,
            None => {
                let modes = read(&folder.join("modes"))?;
                // Connected, but nothing can be shown on it
                let Some(first) = modes.lines().next() else { continue };
                let pixels = mode(first).ok_or_else(|| format!("{}: \"{first}\" isn't a size", folder.join("modes").display()))?;
                (pixels, None)
            }
        };
        screens.push(Screen { name: name.to_owned(), pixels, millimetres });
    }
    screens.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(screens)
}

/// "1920x1080", or "1920x1080i"
fn mode(text: &str) -> Option<(u32, u32)> {
    let (width, height) = text.trim().trim_end_matches('i').split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

type Described = ((u32, u32), Option<(u32, u32)>);

/// The preferred mode and the picture's size, from the EDID's first detailed timing (VESA E-EDID
/// 1.4, 3.10.2), which is the mode Cage picks. `None` if there is none.
fn described(edid: &[u8]) -> Option<Described> {
    if edid.len() < 128 || edid[..8] != [0, 255, 255, 255, 255, 255, 255, 0] {
        return None;
    }
    let timing = &edid[54..72];
    // Without a pixel clock it's some other descriptor.
    if timing[..2] == [0, 0] {
        return None;
    }
    let number = |low: usize, high: u8| u32::from(timing[low]) | u32::from(high) << 8;
    let pixels = (number(2, timing[4] >> 4), number(5, timing[7] >> 4));
    let size = (number(12, timing[14] >> 4), number(13, timing[14] & 0x0f));
    // Some give the picture's shape in place of its size.
    let says = !matches!(size, (0, _) | (_, 0) | (16, 9 | 10) | (160, 90 | 100));
    (pixels.0 > 0 && pixels.1 > 0).then_some((pixels, says.then_some(size)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temporary_directory;

    fn screen(name: &str, pixels: (u32, u32), millimetres: Option<(u32, u32)>) -> Screen {
        Screen { name: name.into(), pixels, millimetres }
    }

    /// An EDID with that first detailed timing, and nothing else that is read
    fn edid(pixels: (u32, u32), size: (u32, u32)) -> Vec<u8> {
        let mut edid = vec![0; 128];
        edid[..8].copy_from_slice(&[0, 255, 255, 255, 255, 255, 255, 0]);
        let high = |n: u32| (n >> 8) as u8;
        edid[54] = 1;
        edid[56] = pixels.0 as u8;
        edid[58] = high(pixels.0) << 4;
        edid[59] = pixels.1 as u8;
        edid[61] = high(pixels.1) << 4;
        edid[66] = size.0 as u8;
        edid[67] = size.1 as u8;
        edid[68] = high(size.0) << 4 | high(size.1);
        edid
    }

    #[test]
    fn a_scale_for_each_kind_of_screen() {
        for (name, pixels, millimetres, scale) in [
            // The Framework 13, for which the screens are designed
            ("eDP-1", (2256, 1504), Some((285, 190)), 1.5),
            // Laptops: 14" full HD, 13.4" WUXGA, 14" 2.8K, 15.6" 4K, and 15.6" of few pixels
            ("eDP-1", (1920, 1080), Some((309, 174)), 1.25),
            ("eDP-1", (1920, 1200), Some((288, 180)), 1.25),
            ("eDP-1", (2880, 1800), Some((302, 188)), 1.75),
            ("eDP-1", (3840, 2160), Some((344, 194)), 2.0),
            ("LVDS-1", (1366, 768), Some((344, 194)), 1.0),
            // Monitors: 24" full HD, 27" QHD, 27" and 32" 4K, 34" ultrawide
            ("HDMI-A-1", (1920, 1080), Some((531, 299)), 1.0),
            ("DP-1", (2560, 1440), Some((597, 336)), 1.0),
            ("DP-1", (3840, 2160), Some((597, 336)), 1.5),
            ("DP-1", (3840, 2160), Some((697, 392)), 1.25),
            ("DP-1", (3440, 1440), Some((797, 334)), 1.0),
            // Televisions, and a projector that doesn't say
            ("HDMI-A-1", (3840, 2160), Some((1210, 680)), 2.0),
            ("HDMI-A-1", (1920, 1080), Some((1210, 680)), 1.0),
            ("HDMI-A-1", (1920, 1080), None, 1.0),
            // Too few pixels to be drawn any larger
            ("eDP-1", (1280, 800), Some((150, 94)), 1.0),
            ("DP-1", (1024, 768), Some((200, 150)), 1.0),
        ] {
            assert_eq!(screen(name, pixels, millimetres).scale(), scale, "{name} {pixels:?} {millimetres:?}");
        }
    }

    #[test]
    fn the_computers_own_screen_decides() {
        let own = screen("eDP-1", (2256, 1504), Some((285, 190)));
        let sharp = screen("DP-1", (3840, 2160), Some((597, 336)));
        let coarse = screen("DP-2", (1920, 1080), Some((531, 299)));
        assert_eq!(scale(&[coarse.clone(), own, sharp.clone()]), 1.5);
        assert_eq!(scale(&[sharp, coarse]), 1.0);
        assert_eq!(scale(&[]), 1.0);
    }

    #[test]
    fn reads_what_a_screen_says() {
        assert_eq!(described(&edid((2256, 1504), (285, 190))), Some(((2256, 1504), Some((285, 190)))));
        assert_eq!(described(&edid((3840, 2160), (1210, 680))), Some(((3840, 2160), Some((1210, 680)))));
        // The shape in place of the size
        assert_eq!(described(&edid((1920, 1080), (160, 90))), Some(((1920, 1080), None)));
        assert_eq!(described(&edid((1920, 1080), (0, 0))), Some(((1920, 1080), None)));
        assert_eq!(described(&[]), None);
        assert_eq!(described(&[0; 128]), None);
    }

    #[test]
    fn finds_the_connected_screens() {
        let drm = temporary_directory("screens");
        let add = |name: &str, status: &str, edid: &[u8], modes: &str| {
            let folder = drm.join(name);
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("status"), format!("{status}\n")).unwrap();
            fs::write(folder.join("edid"), edid).unwrap();
            fs::write(folder.join("modes"), modes).unwrap();
        };
        fs::create_dir(drm.join("card1")).unwrap();
        fs::create_dir(drm.join("renderD128")).unwrap();
        fs::write(drm.join("version"), "drm 1.1.0 20060810\n").unwrap();
        assert_eq!(connected(&drm), Ok(vec![]));
        add("card1-eDP-1", "connected", &edid((2256, 1504), (285, 190)), "2256x1504\n");
        add("card1-DP-1", "disconnected", &[], "");
        // No EDID: its first mode, as the firmware's framebuffer has. And one that can show nothing
        add("card0-Unknown-1", "connected", &[], "1920x1080\n1280x720\n");
        add("card1-DP-2", "connected", &[], "");
        let expected = vec![screen("Unknown-1", (1920, 1080), None), screen("eDP-1", (2256, 1504), Some((285, 190)))];
        assert_eq!(connected(&drm), Ok(expected));
        fs::write(drm.join("card0-Unknown-1/modes"), "big\n").unwrap();
        assert!(connected(&drm).unwrap_err().ends_with("\"big\" isn't a size"));
    }

    #[test]
    fn writes_what_cage_and_the_programs_read() {
        assert_eq!(environment(1.5), "SUNDAY_UI_SCALE=1.5\nXCURSOR_SIZE=36\n");
        assert_eq!(environment(1.0), "SUNDAY_UI_SCALE=1\nXCURSOR_SIZE=24\n");
    }
}
