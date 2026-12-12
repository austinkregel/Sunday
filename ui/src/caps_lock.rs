//! Whether Caps Lock is on, from the light on the keyboard: the toolkit doesn't say.

use std::fs;
use std::path::Path;

/// `lights` is /sys/class/leds, where a keyboard's light is called `input3::capslock`.
/// Without a keyboard there is no light, and no Caps Lock either.
pub fn is_on(lights: &Path) -> bool {
    let entries = fs::read_dir(lights).unwrap_or_else(|e| panic!("cannot read {}: {e}", lights.display()));
    entries.filter_map(Result::ok).filter(|entry| entry.file_name().to_string_lossy().ends_with("::capslock")).any(|entry| {
        // A keyboard can be unplugged while its light is being read.
        fs::read_to_string(entry.path().join("brightness")).is_ok_and(|level| level.trim() != "0")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temporary_directory;

    #[test]
    fn reads_the_light() {
        let lights = temporary_directory("caps-lock");
        let light = |name: &str, level: &str| {
            fs::create_dir_all(lights.join(name)).unwrap();
            fs::write(lights.join(name).join("brightness"), level).unwrap();
        };
        assert!(!is_on(&lights));
        light("input3::numlock", "1\n");
        light("input3::capslock", "0\n");
        assert!(!is_on(&lights));
        light("input9::capslock", "1\n");
        assert!(is_on(&lights));
    }
}
