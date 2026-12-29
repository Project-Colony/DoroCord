//! The themes of `colony/themes`, which every loader carries.
//!
//! The Themes tab lists them for everyone, with no download. One the user
//! turns on or edits is written into the themes folder, and from then on is a
//! file like any other.

use std::sync::LazyLock;

use crate::{
   spec::ThemeSpec,
   store::InstalledTheme,
};

macro_rules! themes {
   ($($file:literal,)*) => {
      &[$(($file, include_str!(concat!("../../../colony/themes/", $file)))),*]
   };
}

/// Every file name and its text, those of one group together.
static FILES: &[(&str, &str)] = themes![
   "doro-sticker-book.theme.css",
   "doro-wallpaper.theme.css",
   "sb-01-eve.theme.css",
   "sb-02-tachy.theme.css",
   "sb-03-lily.theme.css",
   "sb-04-enya.theme.css",
   "sb-05-kaya.theme.css",
   "colony-01-catppuccin-latte.theme.css",
   "colony-02-catppuccin-frappe.theme.css",
   "colony-03-catppuccin-macchiato.theme.css",
   "colony-04-catppuccin-mocha.theme.css",
   "colony-05-gruvbox-light.theme.css",
   "colony-06-gruvbox-dark.theme.css",
   "colony-07-everblush-light.theme.css",
   "colony-08-everblush-dark.theme.css",
   "colony-09-kanagawa-lotus.theme.css",
   "colony-10-kanagawa-wave.theme.css",
   "colony-11-kanagawa-dragon.theme.css",
   "colony-12-nord-dark.theme.css",
   "colony-13-nord-light.theme.css",
   "colony-14-dracula-dark.theme.css",
   "colony-15-dracula-light.theme.css",
   "colony-16-solarized-dark.theme.css",
   "colony-17-solarized-light.theme.css",
   "colony-18-tokyonight-night.theme.css",
   "colony-19-tokyonight-day.theme.css",
   "colony-20-rosepine-main.theme.css",
   "colony-21-rosepine-moon.theme.css",
   "colony-22-rosepine-dawn.theme.css",
   "colony-23-onedark-dark.theme.css",
   "colony-24-onedark-light.theme.css",
   "colony-25-monokai-pro.theme.css",
   "colony-26-monokai-classic.theme.css",
   "colony-27-monokai-spectrum.theme.css",
   "colony-28-ayu-dark.theme.css",
   "colony-29-ayu-mirage.theme.css",
   "colony-30-ayu-light.theme.css",
   "colony-31-everforest-dark.theme.css",
   "colony-32-everforest-light.theme.css",
   "colony-33-material-oceanic.theme.css",
   "colony-34-material-palenight.theme.css",
   "colony-35-material-deepocean.theme.css",
   "colony-36-flexoki-dark.theme.css",
   "colony-37-flexoki-light.theme.css",
   "colony-38-nightfox.theme.css",
   "colony-39-dawnfox.theme.css",
   "colony-40-sonokai-default.theme.css",
   "colony-41-oxocarbon-dark.theme.css",
   "colony-42-oxocarbon-light.theme.css",
   "colony-43-nightowl-dark.theme.css",
   "colony-44-nightowl-light.theme.css",
   "colony-45-iceberg-dark.theme.css",
   "colony-46-iceberg-light.theme.css",
   "colony-47-horizon-dark.theme.css",
   "colony-48-melange-dark.theme.css",
   "colony-49-melange-light.theme.css",
   "colony-50-synthwave-dark.theme.css",
   "colony-51-modus-operandi.theme.css",
   "colony-52-modus-vivendi.theme.css",
];

/// How a file name starts and the heading the Themes tab lists it under, in
/// the tab's order.
pub const GROUPS: [(&str, &str); 3] = [
   ("doro-", "Doro"),
   ("sb-", "Stellar Blade"),
   ("colony-", "Colony"),
];

fn find(file: &str) -> Option<&'static (&'static str, &'static str)> {
   // Windows and macOS take two spellings for one file.
   FILES.iter().find(|(name, _)| name.eq_ignore_ascii_case(file))
}

/// The text of built-in theme `file`.
#[must_use]
pub fn text(file: &str) -> Option<&'static str> {
   find(file).map(|&(_, text)| text)
}

/// The heading for a theme named `file`, `None` when no built-in theme has
/// that name.
#[must_use]
pub fn group(file: &str) -> Option<&'static str> {
   let (name, _) = find(file)?;
   GROUPS
      .iter()
      .find(|(start, _)| name.starts_with(start))
      .map(|&(_, title)| title)
}

/// The built-in themes `installed` has no file of, so a file of the user's
/// shows in place of the one it has the name of.
pub fn missing(installed: &[InstalledTheme]) -> impl Iterator<Item = &'static InstalledTheme> {
   /// Parsed once, as the tab lists them each time it draws.
   static THEMES: LazyLock<Vec<InstalledTheme>> = LazyLock::new(|| {
      FILES
         .iter()
         .map(|&(file, text)| {
            InstalledTheme {
               file: file.to_owned(),
               meta: ThemeSpec::parse_css(text).meta,
            }
         })
         .collect()
   });
   THEMES.iter().filter(|theme| {
      !installed
         .iter()
         .any(|file| file.file.eq_ignore_ascii_case(&theme.file))
   })
}

#[cfg(test)]
mod tests {
   use std::collections::BTreeSet;

   use super::*;

   #[test]
   fn every_theme_of_the_folder_is_built_in_and_themes_something() {
      let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../colony/themes");
      let on_disk: BTreeSet<String> = std::fs::read_dir(folder)
         .unwrap()
         .map(|entry| entry.unwrap().file_name().into_string().unwrap())
         .collect();
      let built_in: BTreeSet<String> = FILES.iter().map(|&(file, _)| file.to_owned()).collect();
      assert_eq!(built_in, on_disk);

      let mut names = BTreeSet::new();
      for &(file, text) in FILES {
         assert!(crate::valid_theme_file(file), "{file}");
         assert!(group(file).is_some(), "{file} has no heading");
         let spec = ThemeSpec::parse_file(file, text).unwrap();
         assert!(spec.is_active(), "{file} themes nothing");
         assert!(spec.elements().problems.is_empty(), "{file}");
         let meta = spec.meta;
         // The gear's dialog reads a file, which one not turned on yet lacks.
         assert!(meta.params.is_empty(), "{file} has settings");
         assert!(meta.author.is_some() && meta.version.is_some(), "{file}");
         let description = meta.description.unwrap_or_default();
         // The card shows the mode only by this.
         let light = meta.mode == Some(crate::ThemeMode::Light);
         let says = |mode| description.to_lowercase().contains(mode);
         assert_eq!((says("light"), says("dark")), (light, !light), "{file}");
         assert!(names.insert(meta.name.clone()), "two themes named {}", meta.name);
      }
   }

   /// Discord draws the server list's add and discover buttons, its folders
   /// and the home button on `background-mod-subtle`.
   #[test]
   fn the_server_lists_buttons_stand_out_on_light_themes() {
      let light = FILES.iter().filter(|(_, text)| text.contains("@mode light"));
      let made = [
         ("client-theme", ".theme-light { --background-secondary: #aff0c0; }"),
         (
            "desktop-themes",
            ":root { --bg-tertiary: #dce0e8; --bg-secondary: #e6e9ef; --bg-primary: #eff1f5; \
             --bg-elevated: #ccd0da; }",
         ),
      ];
      for &(name, css) in light.chain(&made) {
         let tokens = ThemeSpec::parse_css(css).resolve(crate::ThemeMode::Light).tokens;
         let (list, button) = (tokens["background-base-lowest"], tokens["background-mod-subtle"]);
         if list.a == 0 {
            // A wallpaper is behind the list.
            continue;
         }
         let apart = u32::from(button.a)
            * [(list.r, button.r), (list.g, button.g), (list.b, button.b)]
               .map(|(list, button)| u32::from(list.abs_diff(button)))
               .iter()
               .sum::<u32>()
            / 255;
         assert!(apart > 15, "{name}: {apart} apart, 32 in Discord's own");
      }
   }

   /// `transparent` is black without alpha, no color to make the veil of.
   #[test]
   fn a_clear_list_keeps_a_light_themes_buttons_light() {
      for list in ["transparent", "rgba(0, 0, 0, 0.05)"] {
         let css = format!(":root {{ --bg-tertiary: {list}; --bg-primary: #ffffff; }}");
         let tokens = ThemeSpec::parse_css(&css).resolve(crate::ThemeMode::Light).tokens;
         let button = tokens["background-mod-subtle"];
         assert!(button.r > 200, "{list}: {button:?}");
      }
   }

   #[test]
   fn a_file_takes_the_place_of_the_built_in_theme_it_has_the_name_of() {
      let count = |files: &[&str]| {
         let installed: Vec<InstalledTheme> = files
            .iter()
            .map(|&file| {
               InstalledTheme {
                  file: file.to_owned(),
                  meta: crate::ThemeMeta::default(),
               }
            })
            .collect();
         missing(&installed).count()
      };
      assert_eq!(count(&[]), FILES.len());
      assert_eq!(count(&["mine.theme.css"]), FILES.len());
      assert_eq!(
         count(&["sb-01-eve.theme.css", "Colony-12-Nord-Dark.theme.css"]),
         FILES.len() - 2
      );
      assert_eq!(group("sb-01-eve.theme.css"), Some("Stellar Blade"));
      assert_eq!(group("colony-mine.theme.css"), None);
   }
}
