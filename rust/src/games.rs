use crate::{ACCENT, BORDER, MUTED, SURFACE, data_directory, download_json, i18n::Lang};
use eframe::egui::{self, Align, Frame, Layout, Margin, RichText, TextEdit, Vec2};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};

const BUNDLED_CATALOG: &str = include_str!(concat!(env!("OUT_DIR"), "/game-catalog.txt"));
const GAME_CATALOG_URL: &str = "https://discord.com/api/v9/applications/detectable";
const NON_GAME_CATALOG_URL: &str = "https://discord.com/api/v9/applications/non-games/detectable";
const CACHE_NAME: &str = "rust-game-catalog-v2.txt";
const INVALID_FILENAME_CHARS: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// A detectable Windows game and the relative executable path Discord looks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GameEntry {
    pub(crate) title: String,
    pub(crate) exe_path: String,
    pub(crate) is_custom: bool,
}

impl GameEntry {
    pub(crate) fn exe_name(&self) -> &str {
        self.exe_path
            .rsplit('\\')
            .next()
            .unwrap_or(&self.exe_path)
    }

    pub(crate) fn fake_game_dir(&self, base_dir: &Path) -> PathBuf {
        let root = base_dir.join("fake_games");
        if self.is_custom {
            return root.join("Custom");
        }
        let folder = sanitize_folder_name(&self.title);
        let mut dir = root.join(folder);
        if let Some((parent, _)) = self.exe_path.rsplit_once('\\') {
            for segment in parent.split('\\') {
                if !segment.is_empty() {
                    dir.push(segment);
                }
            }
        }
        dir
    }

    pub(crate) fn custom(input: &str, lang: Lang) -> Result<Self, String> {
        let mut name = input.trim().to_owned();
        if name.is_empty() {
            return Err(lang
                .pick("Enter the game's .exe filename.", "Введите имя .exe файла игры.")
                .to_owned());
        }
        if name.contains('/') || name.contains('\\') {
            return Err(lang
                .pick(
                    "Enter only the filename without folders (e.g. game.exe).",
                    "Укажите только имя файла без папок (например, game.exe).",
                )
                .to_owned());
        }
        if !name.to_ascii_lowercase().ends_with(".exe") {
            name.push_str(".exe");
        }
        let normalized = normalize_exe_path(&name).ok_or_else(|| {
            lang.pick(
                "Invalid Windows .exe filename.",
                "Недопустимое имя .exe файла для Windows.",
            )
            .to_owned()
        })?;
        Ok(Self {
            title: normalized.clone(),
            exe_path: normalized,
            is_custom: true,
        })
    }
}

enum CatalogFeedback {
    None,
    UpToDate,
    Added(usize),
    Error,
}

#[derive(Default)]
pub(crate) struct GameSearch {
    entries: BTreeMap<String, GameEntry>,
    query: String,
    feedback: CatalogFeedback,
    pending: Option<Receiver<Result<Vec<(String, String)>, String>>>,
}

impl Default for CatalogFeedback {
    fn default() -> Self {
        Self::None
    }
}

impl GameSearch {
    pub(crate) fn load(ctx: &egui::Context) -> Self {
        let mut games = Self::default();
        games.merge_lines(BUNDLED_CATALOG.lines());
        if let Ok(folder) = data_directory() {
            let old = fs::read_to_string(folder.join("games.txt")).unwrap_or_default();
            games.merge_lines(old.lines());
            let cached = fs::read_to_string(folder.join(CACHE_NAME)).unwrap_or_default();
            games.merge_lines(cached.lines());
        }
        games.refresh(ctx);
        games
    }

    pub(crate) fn set_query(&mut self, query: &str) {
        self.query = query.trim().to_owned();
    }

    pub(crate) fn default_entry(&self) -> Option<GameEntry> {
        for preferred in [
            "genshin impact",
            "honkai: star rail",
            "valorant",
            "fortnite",
            "cyberpunk 2077",
            "dota 2",
        ] {
            if let Some(entry) = self.entries.get(preferred) {
                return Some(entry.clone());
            }
        }
        self.entries.values().next().cloned()
    }

    pub(crate) fn find_for_quest(
        &self,
        game: &str,
        title: &str,
        application: Option<&str>,
    ) -> Option<GameEntry> {
        let mut candidates = Vec::new();
        if let Some(app) = application {
            candidates.push(app.trim());
        }
        candidates.push(game.trim());
        candidates.push(title.trim());

        for candidate in &candidates {
            if candidate.is_empty() {
                continue;
            }
            let key = candidate.to_lowercase();
            if let Some(entry) = self.entries.get(&key) {
                return Some(entry.clone());
            }
            for stripped in strip_quest_suffixes(&key) {
                if let Some(entry) = self.entries.get(&stripped) {
                    return Some(entry.clone());
                }
            }
        }

        if candidates.iter().any(|text| {
            let lower = text.to_lowercase();
            lower.ends_with(" on roblox") || lower.ends_with(" by roblox")
        }) {
            if let Some(roblox) = self.entries.get("roblox") {
                return Some(roblox.clone());
            }
        }

        for candidate in &candidates {
            let norm = normalize_lookup(candidate);
            if norm.len() < 3 {
                continue;
            }
            if let Some(entry) = self
                .entries
                .values()
                .find(|entry| normalize_lookup(&entry.title) == norm)
            {
                return Some(entry.clone());
            }
        }

        None
    }

    fn merge_lines<'a>(&mut self, lines: impl IntoIterator<Item = &'a str>) -> usize {
        let before = self.entries.len();
        for line in lines {
            if let Some((title, exe)) = parse_catalog_line(line) {
                insert_entry(&mut self.entries, &title, &exe);
            }
        }
        self.entries.len() - before
    }

    fn merge_pairs(&mut self, pairs: Vec<(String, String)>) -> usize {
        let before = self.entries.len();
        for (title, exe) in pairs {
            insert_entry(&mut self.entries, &title, &exe);
        }
        self.entries.len() - before
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        let (send, receive) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = send.send(update_cache());
            ctx.request_repaint();
        });
        self.pending = Some(receive);
    }

    pub(crate) fn poll_refresh(&mut self) {
        if let Some(receive) = &self.pending {
            match receive.try_recv() {
                Ok(Ok(pairs)) => {
                    self.pending = None;
                    let added = self.merge_pairs(pairs);
                    self.feedback = if added == 0 {
                        CatalogFeedback::UpToDate
                    } else {
                        CatalogFeedback::Added(added)
                    };
                }
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.feedback = CatalogFeedback::Error;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, lang: Lang) -> Option<GameEntry> {
        ui.horizontal(|ui| {
            ui.heading(RichText::new(lang.pick("Games", "Игры")).size(30.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let button = egui::Button::new(lang.pick("Refresh catalog", "Обновить каталог"))
                    .min_size(Vec2::new(135.0, 32.0));
                if ui.add_enabled(self.pending.is_none(), button).clicked() {
                    self.refresh(ui.ctx());
                }
            });
        });
        let changed = ui
            .add(
                TextEdit::singleline(&mut self.query)
                    .hint_text(lang.pick(
                        "Search by game title or .exe",
                        "Поиск по названию игры или .exe",
                    ))
                    .desired_width(ui.available_width()),
            )
            .changed();
        let query = self.query.trim().to_lowercase();
        let results: Vec<_> = self
            .entries
            .iter()
            .filter_map(|(key, entry)| {
                (key.contains(&query) || entry.exe_path.to_lowercase().contains(&query))
                    .then_some(entry)
            })
            .collect();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(match lang {
                    Lang::En => format!("Found: {} of {}", results.len(), self.entries.len()),
                    Lang::Ru => format!("Найдено: {} из {}", results.len(), self.entries.len()),
                })
                .color(MUTED),
            );
            if self.pending.is_some() {
                ui.spinner();
                ui.label(
                    RichText::new(lang.pick("Updating catalog…", "Обновляю каталог…")).color(MUTED),
                );
            } else {
                let feedback_text = match self.feedback {
                    CatalogFeedback::None => None,
                    CatalogFeedback::UpToDate => Some(
                        lang.pick(
                            "Catalog updated. No new games.",
                            "Каталог обновлён. Новых игр нет.",
                        )
                        .to_owned(),
                    ),
                    CatalogFeedback::Added(added) => Some(match lang {
                        Lang::En => format!("Games added: {added}"),
                        Lang::Ru => format!("Добавлено игр: {added}"),
                    }),
                    CatalogFeedback::Error => Some(
                        lang.pick(
                            "Refresh unavailable. Showing saved catalog.",
                            "Обновление недоступно. Показан сохранённый каталог.",
                        )
                        .to_owned(),
                    ),
                };
                if let Some(text) = feedback_text {
                    ui.label(RichText::new(text).color(ACCENT));
                }
            }
        });
        if results.is_empty() {
            ui.label(lang.pick(
                "Nothing found for this query.",
                "По этому запросу ничего не найдено.",
            ));
            return None;
        }

        let mut picked = None;
        let mut scroll = egui::ScrollArea::vertical().id_salt("game-search-results");
        if changed {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show_rows(ui, 36.0, results.len(), |ui, range| {
            for entry in &results[range] {
                Frame::new()
                    .fill(SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, BORDER))
                    .corner_radius(6)
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.set_min_height(24.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.button(lang.pick("Select", "Выбрать")).clicked() {
                                    picked = Some((*entry).clone());
                                }
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(egui::Label::new(entry.title.as_str()).truncate())
                                        .on_hover_text(&entry.exe_path);
                                });
                            });
                        });
                    });
            }
        });
        picked
    }
}

fn parse_catalog_line(line: &str) -> Option<(String, String)> {
    let line = line.trim_start_matches('\u{feff}');
    let (title, exe) = line.rsplit_once('|')?;
    let title = title.trim();
    if title.is_empty() || title.chars().any(char::is_control) {
        return None;
    }
    let exe = normalize_exe_path(exe)?;
    Some((title.to_owned(), exe))
}

fn insert_entry(entries: &mut BTreeMap<String, GameEntry>, title: &str, exe_path: &str) {
    let title = title.trim();
    if title.is_empty() || title.chars().any(char::is_control) {
        return;
    }
    let Some(exe_path) = normalize_exe_path(exe_path) else {
        return;
    };
    entries
        .entry(title.to_lowercase())
        .or_insert_with(|| GameEntry {
            title: title.to_owned(),
            exe_path,
            is_custom: false,
        });
}

/// Validates and normalizes a relative Windows executable path (`dir\game.exe`).
pub(crate) fn normalize_exe_path(raw: &str) -> Option<String> {
    let normalized = raw.trim().trim_start_matches('>').replace('/', "\\");
    if normalized.is_empty()
        || !normalized.to_ascii_lowercase().ends_with(".exe")
        || normalized.contains(':')
    {
        return None;
    }
    let segments: Vec<_> = normalized.split('\\').collect();
    if segments.iter().any(|segment| !is_valid_segment(segment)) {
        return None;
    }
    Some(segments.join("\\"))
}

fn is_valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && !segment.ends_with('.')
        && !segment.ends_with(' ')
        && !segment
            .chars()
            .any(|ch| ch.is_control() || INVALID_FILENAME_CHARS.contains(&ch))
        && !is_reserved_device_name(segment)
}

fn is_reserved_device_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or("");
    let upper = stem.to_ascii_uppercase();
    matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit())
}

pub(crate) fn sanitize_folder_name(title: &str) -> String {
    let mut folder: String = title
        .chars()
        .map(|ch| {
            if ch.is_control() || INVALID_FILENAME_CHARS.contains(&ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    while folder.ends_with(' ') || folder.ends_with('.') {
        folder.pop();
    }
    if folder.is_empty() || is_reserved_device_name(&folder) {
        folder.insert(0, '_');
    }
    folder
}

fn strip_quest_suffixes(lower: &str) -> Vec<String> {
    let mut out = Vec::new();
    for suffix in [" (free)", " on roblox", " by roblox", " early access"] {
        if let Some(stripped) = lower.strip_suffix(suffix) {
            let trimmed = stripped.trim();
            if !trimmed.is_empty() {
                out.push(trimmed.to_owned());
            }
        }
    }
    if let Some(stripped) = lower
        .strip_suffix(" (free)")
        .and_then(|s| s.trim().strip_suffix(" early access"))
    {
        let trimmed = stripped.trim();
        if !trimmed.is_empty() {
            out.push(trimmed.to_owned());
        }
    }
    out
}

fn normalize_lookup(text: &str) -> String {
    text.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn read_cache(folder: &Path) -> Vec<(String, String)> {
    fs::read_to_string(folder.join(CACHE_NAME))
        .unwrap_or_default()
        .lines()
        .filter_map(parse_catalog_line)
        .collect()
}

#[derive(Deserialize)]
struct Game {
    name: String,
    executables: Option<Vec<Platform>>,
}

#[derive(Deserialize)]
struct Platform {
    os: String,
    name: Option<String>,
    #[serde(default)]
    is_launcher: Option<bool>,
}

fn pick_win32_executable(platforms: Vec<Platform>) -> Option<String> {
    let mut fallback = None;
    for platform in platforms {
        if platform.os != "win32" {
            continue;
        }
        let Some(exe) = platform.name.as_deref().and_then(normalize_exe_path) else {
            continue;
        };
        if !platform.is_launcher.unwrap_or(false) {
            return Some(exe);
        }
        if fallback.is_none() {
            fallback = Some(exe);
        }
    }
    fallback
}

fn update_cache() -> Result<Vec<(String, String)>, String> {
    let (games, non_games): (Vec<Game>, Option<Vec<Game>>) = thread::scope(|scope| {
        let non_games = scope.spawn(|| download_json::<Vec<Game>>(NON_GAME_CATALOG_URL).ok());
        let games = download_json::<Vec<Game>>(GAME_CATALOG_URL)?;
        let non_games = non_games.join().ok().flatten();
        Ok::<_, String>((games, non_games))
    })?;
    let mut entries = BTreeMap::new();
    for game in games.into_iter().chain(non_games.into_iter().flatten()) {
        let Some(platforms) = game.executables else {
            continue;
        };
        if let Some(exe) = pick_win32_executable(platforms) {
            insert_entry(&mut entries, &game.name, &exe);
        }
    }
    if entries.is_empty() {
        return Err("Discord game catalog returned no Windows titles".to_owned());
    }
    let folder = data_directory().map_err(|error| error.to_string())?;
    for (title, exe) in read_cache(&folder) {
        insert_entry(&mut entries, &title, &exe);
    }
    let pairs: Vec<_> = entries
        .into_values()
        .map(|entry| (entry.title, entry.exe_path))
        .collect();
    save_cache(&folder, &pairs).map_err(|error| error.to_string())?;
    Ok(pairs)
}

fn save_cache(folder: &Path, pairs: &[(String, String)]) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let mut temporary = tempfile::NamedTempFile::new_in(folder)?;
    let serialized: Vec<_> = pairs
        .iter()
        .map(|(title, exe)| format!("{title}|{exe}"))
        .collect();
    temporary.write_all(serialized.join("\n").as_bytes())?;
    temporary.as_file().sync_all()?;
    temporary.persist(folder.join(CACHE_NAME))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_valid_and_rejects_unsafe_paths() {
        assert_eq!(
            normalize_exe_path(">_retail_/wow.exe").as_deref(),
            Some("_retail_\\wow.exe")
        );
        assert_eq!(normalize_exe_path("../evil.exe"), None);
        assert_eq!(normalize_exe_path("C:\\evil.exe"), None);
        assert_eq!(normalize_exe_path("CON.exe"), None);
        assert_eq!(normalize_exe_path("dir/nul.exe"), None);
        assert_eq!(normalize_exe_path("readme.txt"), None);
        assert_eq!(normalize_exe_path("bad|.exe"), None);
    }

    #[test]
    fn custom_exe_validation_appends_extension_and_blocks_paths() {
        let entry = GameEntry::custom("endfield", Lang::En).expect("valid custom name");
        assert_eq!(entry.exe_name(), "endfield.exe");
        assert!(entry.is_custom);
        assert!(GameEntry::custom("sub\\endfield.exe", Lang::En).is_err());
        assert!(GameEntry::custom("CON", Lang::En).is_err());
    }

    #[test]
    fn sanitizes_reserved_and_special_folder_names() {
        assert_eq!(sanitize_folder_name("CON"), "_CON");
        assert_eq!(sanitize_folder_name("A: B / C."), "A_ B _ C");
    }

    #[test]
    fn quest_matching_handles_suffixes_and_roblox() {
        let mut search = GameSearch::default();
        insert_entry(&mut search.entries, "ARKHERON", "arkheron.exe");
        insert_entry(&mut search.entries, "Roblox", "robloxplayerbeta.exe");

        let ark = search
            .find_for_quest(
                "ARKHERON Early Access (FREE)",
                "ARKHERON Early Access",
                None,
            )
            .expect("should match ARKHERON");
        assert_eq!(ark.title, "ARKHERON");

        let rbx = search
            .find_for_quest("Untitled Boxing Game on Roblox", "Untitled Boxing Game", None)
            .expect("should match Roblox");
        assert_eq!(rbx.title, "Roblox");
    }

    #[test]
    fn prefers_non_launcher_win32_executable() {
        let platforms = vec![
            Platform {
                os: "win32".to_owned(),
                name: Some("evelauncher.exe".to_owned()),
                is_launcher: Some(true),
            },
            Platform {
                os: "win32".to_owned(),
                name: Some("exefile.exe".to_owned()),
                is_launcher: Some(false),
            },
        ];
        assert_eq!(
            pick_win32_executable(platforms).as_deref(),
            Some("exefile.exe")
        );
    }
}
