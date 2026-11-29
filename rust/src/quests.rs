use crate::{
    ACCENT, BORDER, MUTED, SURFACE, data_directory, download_json,
    i18n::Lang,
    runner::{QuestRunner, format_clock},
};
use chrono::{DateTime, Duration as ChronoDuration, Local, Utc};
use eframe::egui::{self, Align, Color32, Frame, Layout, Margin, ProgressBar, RichText};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    fs,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};

const FEED: &str = "https://api.discordquest.com/api/quests";
const REGIONS_FEED: &str = "https://api.discordquest.com/api/regions";
const CACHE: &str = "rust-quests.json";
const REFRESH_INTERVAL: Duration = Duration::from_secs(600);
const DEADLINE_TICK: Duration = Duration::from_secs(60);
const GREEN: Color32 = Color32::from_rgb(87, 242, 135);
const AMBER: Color32 = Color32::from_rgb(240, 178, 82);
const RUNNING_BLUE: Color32 = Color32::from_rgb(88, 101, 242);
const DEADLINE_FILL: Color32 = Color32::from_rgb(78, 88, 122);

const REGIONS: &[(&str, &str, &str)] = &[
    ("", "Global", "Международные"),
    ("RU", "Russia", "Россия"),
    ("AU", "Australia", "Австралия"),
    ("AT", "Austria", "Австрия"),
    ("AR", "Argentina", "Аргентина"),
    ("BE", "Belgium", "Бельгия"),
    ("BR", "Brazil", "Бразилия"),
    ("GB", "United Kingdom", "Великобритания"),
    ("DE", "Germany", "Германия"),
    ("DK", "Denmark", "Дания"),
    ("IN", "India", "Индия"),
    ("ID", "Indonesia", "Индонезия"),
    ("IE", "Ireland", "Ирландия"),
    ("ES", "Spain", "Испания"),
    ("IT", "Italy", "Италия"),
    ("CA", "Canada", "Канада"),
    ("MX", "Mexico", "Мексика"),
    ("NL", "Netherlands", "Нидерланды"),
    ("NZ", "New Zealand", "Новая Зеландия"),
    ("NO", "Norway", "Норвегия"),
    ("PL", "Poland", "Польша"),
    ("PT", "Portugal", "Португалия"),
    ("SA", "Saudi Arabia", "Саудовская Аравия"),
    ("SG", "Singapore", "Сингапур"),
    ("US", "United States", "США"),
    ("TH", "Thailand", "Таиланд"),
    ("TW", "Taiwan", "Тайвань"),
    ("TR", "Turkey", "Турция"),
    ("UA", "Ukraine", "Украина"),
    ("FI", "Finland", "Финляндия"),
    ("PH", "Philippines", "Филиппины"),
    ("FR", "France", "Франция"),
    ("CZ", "Czechia", "Чехия"),
    ("CH", "Switzerland", "Швейцария"),
    ("SE", "Sweden", "Швеция"),
    ("KR", "South Korea", "Южная Корея"),
    ("JP", "Japan", "Япония"),
];

#[derive(Clone)]
pub(crate) struct QuestSelection {
    pub(crate) id: String,
    pub(crate) game: String,
    pub(crate) title: String,
    pub(crate) application: Option<String>,
    pub(crate) pc_seconds: u64,
}

pub(crate) enum QuestAction {
    None,
    RefreshResetCompleted,
    Launch(QuestSelection),
    Configure(QuestSelection),
    Stop(String),
    SetCompleted { id: String, completed: bool },
}

#[derive(Deserialize, Serialize)]
struct Snapshot {
    checked_at: DateTime<Utc>,
    quests: Vec<Quest>,
}

#[derive(Deserialize, Serialize)]
struct Quest {
    id: String,
    game: String,
    title: String,
    #[serde(default)]
    application: Option<String>,
    orbs: u64,
    #[serde(default)]
    starts: Option<DateTime<Utc>>,
    ends: DateTime<Utc>,
    tasks: Vec<Task>,
    needs_all_tasks: bool,
    territory: Option<Territory>,
}

impl Quest {
    fn desktop_seconds(&self) -> Option<u64> {
        self.tasks
            .iter()
            .find(|task| task.platform == "ПК")
            .map(|task| task.seconds)
    }
}

#[derive(Deserialize, Serialize)]
struct Task {
    platform: String,
    seconds: u64,
}

#[derive(Deserialize, Serialize)]
struct Territory {
    global: bool,
    included: Vec<String>,
    excluded: Vec<String>,
}

impl Territory {
    fn matches(&self, region: &str) -> bool {
        if region.is_empty() {
            return self.global && self.included.is_empty() && self.excluded.is_empty();
        }
        !self.excluded.iter().any(|code| code == region)
            && if self.included.is_empty() {
                self.global
            } else {
                self.included.iter().any(|code| code == region)
            }
    }
}

pub(crate) struct QuestList {
    snapshot: Option<Snapshot>,
    region: String,
    pending: Option<Receiver<Result<(Snapshot, bool), String>>>,
    next_refresh: Instant,
    refresh_error: bool,
    cache_error: bool,
    region_error: bool,
}

impl QuestList {
    pub(crate) fn load() -> Self {
        let snapshot: Option<Snapshot> = data_directory()
            .ok()
            .and_then(|folder| fs::read(folder.join(CACHE)).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let age = snapshot
            .as_ref()
            .and_then(|data| (Utc::now() - data.checked_at).to_std().ok());
        let wait = age.map_or(Duration::ZERO, |age| REFRESH_INTERVAL.saturating_sub(age));
        Self {
            snapshot,
            region: read_region(),
            pending: None,
            next_refresh: Instant::now() + wait,
            refresh_error: false,
            cache_error: false,
            region_error: false,
        }
    }

    fn refresh(&mut self, ctx: &egui::Context) {
        let (send, receive) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let _ = send.send(fetch().map(|snapshot| {
                let saved = save_cache(&snapshot).is_ok();
                (snapshot, saved)
            }));
            ctx.request_repaint();
        });
        self.pending = Some(receive);
        self.refresh_error = false;
        self.next_refresh = Instant::now() + REFRESH_INTERVAL;
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, runner: &QuestRunner, lang: Lang) -> QuestAction {
        let mut action = QuestAction::None;

        if let Some(receive) = &self.pending {
            match receive.try_recv() {
                Ok(Ok((snapshot, saved))) => {
                    self.snapshot = Some(snapshot);
                    self.cache_error = !saved;
                    self.pending = None;
                }
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                    self.refresh_error = true;
                    self.pending = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        let wait = self.next_refresh.saturating_duration_since(Instant::now());
        if wait.is_zero() && self.pending.is_none() {
            self.refresh(ui.ctx());
        } else {
            // Update quest deadline bars once per minute instead of every second.
            ui.ctx().request_repaint_after(wait.min(DEADLINE_TICK));
        }

        ui.horizontal(|ui| {
            ui.heading(RichText::new(lang.pick("Quests", "Квесты")).size(30.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        self.pending.is_none(),
                        egui::Button::new(lang.pick("Refresh", "Обновить")),
                    )
                    .clicked()
                {
                    self.refresh(ui.ctx());
                    action = QuestAction::RefreshResetCompleted;
                }
                let region_name = REGIONS
                    .iter()
                    .find(|(code, _, _)| *code == self.region)
                    .map_or(self.region.as_str(), |(_, en, ru)| lang.pick(en, ru));
                let mut region = self.region.clone();
                egui::ComboBox::from_id_salt("quest-region")
                    .selected_text(region_name)
                    .show_ui(ui, |ui| {
                        for &(code, en, ru) in REGIONS {
                            ui.selectable_value(&mut region, code.to_owned(), lang.pick(en, ru));
                        }
                    });
                if region != self.region {
                    self.region_error = !save_region(&region);
                    self.region = region;
                }
            });
        });

        if self.region_error {
            ui.label(lang.pick(
                "Region applies until exit. Could not save selection.",
                "Регион действует до закрытия программы. Сохранить выбор не удалось.",
            ));
        }
        if self.pending.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(lang.pick("Refreshing…", "Обновляю список…"));
            });
        } else if self.refresh_error {
            ui.label(if self.snapshot.is_some() {
                lang.pick(
                    "Refresh unavailable. Showing saved list.",
                    "Обновление недоступно. Показан сохранённый список.",
                )
            } else {
                lang.pick(
                    "Quest list unavailable. Try refreshing later.",
                    "Список квестов недоступен. Попробуй обновить позже.",
                )
            });
        } else if self.cache_error {
            ui.label(lang.pick(
                "List updated. Could not save cache.",
                "Список обновлён. Сохранить кеш не удалось.",
            ));
        } else if let Some(data) = &self.snapshot {
            let checked = data.checked_at.with_timezone(&Local).format("%H:%M");
            ui.label(
                RichText::new(match lang {
                    Lang::En => format!("Updated at {checked}"),
                    Lang::Ru => format!("Обновлено в {checked}"),
                })
                .color(MUTED),
            );
        }

        let Some(data) = &self.snapshot else {
            return action;
        };
        let now = Utc::now();
        let mut quests: Vec<_> = data
            .quests
            .iter()
            .filter(|quest| {
                quest.ends > now
                    && quest
                        .territory
                        .as_ref()
                        .is_none_or(|rule| rule.matches(&self.region))
            })
            .collect();
        if quests.is_empty() {
            ui.label(lang.pick(
                "No active Orbs quests for the selected region.",
                "Для выбранного региона нет активных квестов за Orbs.",
            ));
            return action;
        }

        // Move completed quests to the bottom of the list.
        quests.sort_by_key(|quest| runner.is_quest_completed(&quest.id));

        egui::ScrollArea::vertical()
            .id_salt("quest-list")
            .show(ui, |ui| {
                for quest in quests {
                    let card_action = quest_card(ui, quest, now, runner, lang);
                    if !matches!(card_action, QuestAction::None) {
                        action = card_action;
                    }
                }
            });
        action
    }
}

fn quest_card(
    ui: &mut egui::Ui,
    quest: &Quest,
    now: DateTime<Utc>,
    runner: &QuestRunner,
    lang: Lang,
) -> QuestAction {
    let mut action = QuestAction::None;
    let progress_snap = runner.progress_for_quest(&quest.id);
    let is_running = progress_snap.is_some_and(|p| p.is_running);
    let mut is_completed = progress_snap.is_some_and(|p| p.is_completed);

    let border_color = if is_running {
        RUNNING_BLUE
    } else if is_completed {
        GREEN
    } else {
        BORDER
    };

    Frame::new()
        .fill(SURFACE)
        .stroke(egui::Stroke::new(1.0_f32, border_color))
        .corner_radius(8)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let title_color = if is_completed {
                    MUTED
                } else {
                    Color32::from_rgb(240, 242, 250)
                };
                ui.label(
                    RichText::new(&quest.game)
                        .size(17.0)
                        .strong()
                        .color(title_color),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format!("{} Orbs", quest.orbs)).color(ACCENT));
                });
            });

            if !is_duplicate_subtitle(&quest.game, &quest.title) {
                ui.label(RichText::new(&quest.title).color(MUTED));
            }

            let desktop_secs = quest.desktop_seconds();
            ui.horizontal(|ui| {
                if ui
                    .checkbox(&mut is_completed, lang.pick("Completed", "Завершено"))
                    .changed()
                {
                    action = QuestAction::SetCompleted {
                        id: quest.id.clone(),
                        completed: is_completed,
                    };
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if is_running {
                        if ui.button(lang.pick("⏹ Stop", "⏹ Стоп")).clicked() {
                            action = QuestAction::Stop(quest.id.clone());
                        }
                    } else if let Some(pc_seconds) = desktop_secs {
                        let selection = QuestSelection {
                            id: quest.id.clone(),
                            game: quest.game.clone(),
                            title: quest.title.clone(),
                            application: quest.application.clone(),
                            pc_seconds,
                        };
                        if ui
                            .button("⚙")
                            .on_hover_text(lang.pick("Configure launch", "Настроить запуск"))
                            .clicked()
                        {
                            action = QuestAction::Configure(selection.clone());
                        }
                        if ui.button(lang.pick("▶ Launch", "▶ Запустить")).clicked() {
                            action = QuestAction::Launch(selection);
                        }
                    } else {
                        ui.label(
                            RichText::new(lang.pick("Console / mobile only", "Только консоль/телефон"))
                                .color(MUTED),
                        );
                    }
                });
            });

            if let Some(snap) = progress_snap {
                if snap.is_running {
                    let elapsed = snap.total_secs.saturating_sub(snap.remaining_secs);
                    let progress_label = match lang {
                        Lang::En => format!(
                            "Running: {} / {} ({} left)",
                            format_clock(elapsed),
                            format_clock(snap.total_secs),
                            format_clock(snap.remaining_secs)
                        ),
                        Lang::Ru => format!(
                            "Выполняется: {} / {} (осталось {})",
                            format_clock(elapsed),
                            format_clock(snap.total_secs),
                            format_clock(snap.remaining_secs)
                        ),
                    };
                    ui.add_space(4.0);
                    ui.label(RichText::new(progress_label).size(12.0).color(ACCENT));
                    ui.add(
                        ProgressBar::new(snap.progress)
                            .desired_height(6.0)
                            .fill(RUNNING_BLUE),
                    );
                }
            }

            let (deadline_fraction, deadline_text, soon) =
                deadline_progress(quest.starts, quest.ends, now, lang);
            ui.add_space(4.0);
            ui.label(
                RichText::new(deadline_text)
                    .size(12.0)
                    .color(if soon { AMBER } else { MUTED }),
            );
            ui.add(
                ProgressBar::new(deadline_fraction)
                    .desired_height(4.0)
                    .fill(if soon { AMBER } else { DEADLINE_FILL }),
            );
        });
    action
}

fn is_duplicate_subtitle(game: &str, title: &str) -> bool {
    let clean = |s: &str| {
        let lower = s.trim().to_lowercase();
        let mut cur = lower.as_str();
        for suffix in [" (free)", " on roblox", " by roblox", " early access"] {
            if let Some(stripped) = cur.strip_suffix(suffix) {
                cur = stripped.trim();
            }
        }
        cur.to_owned()
    };
    let g = clean(game);
    let t = clean(title);
    g == t || g.contains(&t) || t.contains(&g)
}

fn deadline_progress(
    starts: Option<DateTime<Utc>>,
    ends: DateTime<Utc>,
    now: DateTime<Utc>,
    lang: Lang,
) -> (f32, String, bool) {
    let remaining = (ends - now).max(ChronoDuration::zero());
    let total = starts
        .map(|s| ends - s)
        .filter(|d| *d > ChronoDuration::zero())
        .unwrap_or_else(|| ChronoDuration::days(7));
    let fraction =
        (remaining.num_seconds() as f32 / total.num_seconds().max(1) as f32).clamp(0.0, 1.0);

    let total_mins = remaining.num_minutes();
    let days = total_mins / (60 * 24);
    let hours = (total_mins / 60) % 24;
    let mins = total_mins % 60;

    let remaining_str = match lang {
        Lang::En => {
            if days > 0 {
                if hours > 0 {
                    format!("Ends in: {days}d {hours}h")
                } else {
                    format!("Ends in: {days}d")
                }
            } else if hours > 0 {
                if mins > 0 {
                    format!("Ends in: {hours}h {mins}m")
                } else {
                    format!("Ends in: {hours}h")
                }
            } else if mins > 0 {
                format!("Ends in: {mins}m")
            } else {
                "Ends in: < 1m".to_owned()
            }
        }
        Lang::Ru => {
            if days > 0 {
                if hours > 0 {
                    format!("До конца квеста: {days} д {hours} ч")
                } else {
                    format!("До конца квеста: {days} д")
                }
            } else if hours > 0 {
                if mins > 0 {
                    format!("До конца квеста: {hours} ч {mins} мин")
                } else {
                    format!("До конца квеста: {hours} ч")
                }
            } else if mins > 0 {
                format!("До конца квеста: {mins} мин")
            } else {
                "До конца квеста: < 1 мин".to_owned()
            }
        }
    };

    let soon = remaining < ChronoDuration::hours(24);
    (fraction, remaining_str, soon)
}

#[derive(Deserialize)]
struct RegionFeed {
    quests: Vec<Value>,
}

fn fetch() -> Result<Snapshot, String> {
    let (entries, regions): (Vec<Value>, RegionFeed) = thread::scope(|scope| {
        let regions = scope.spawn(|| download_json(REGIONS_FEED));
        let entries = download_json(FEED);
        let regions = regions
            .join()
            .map_err(|_| "Region request failed".to_owned())?;
        Ok::<_, String>((entries?, regions?))
    })?;
    let now = Utc::now();
    let availability: HashMap<_, _> = regions
        .quests
        .iter()
        .filter_map(|entry| Some((entry["id"].as_str()?, entry)))
        .collect();
    let mut quests: Vec<_> = entries
        .iter()
        .filter_map(|entry| {
            let region = availability.get(entry["id"].as_str()?).copied();
            parse_quest(entry, region, now)
        })
        .collect();
    quests.sort_by_key(|quest| (quest.territory.is_none(), quest.ends));
    Ok(Snapshot {
        checked_at: now,
        quests,
    })
}

fn parse_quest(entry: &Value, region: Option<&Value>, now: DateTime<Utc>) -> Option<Quest> {
    if entry["preview"] == true || region.is_some_and(|region| region["show_age_gate"] == true) {
        return None;
    }
    let config = &entry["config"];
    // This browser campaign uses the same task type as PC games.
    if config["application"]["id"] == "1491208267928703226" {
        return None;
    }
    let starts: DateTime<Utc> = config["starts_at"].as_str()?.parse().ok()?;
    let ends: DateTime<Utc> = config["expires_at"].as_str()?.parse().ok()?;
    if starts > now || ends <= now {
        return None;
    }
    let orbs = config["rewards_config"]["rewards"]
        .as_array()?
        .iter()
        .filter(|reward| reward["type"] == 4)
        .filter_map(|reward| reward["orb_quantity"].as_u64())
        .filter(|orbs| *orbs > 0)
        .max()?;
    let task_config = config
        .get("task_config_v2")
        .filter(|value| !value.is_null())
        .unwrap_or(&config["task_config"]);
    let needs_all_tasks = task_config["join_operator"] == "and";
    let raw_tasks = task_config["tasks"].as_object()?;
    let mut tasks = Vec::new();
    for (key, value) in raw_tasks {
        let platform = match key.as_str() {
            "PLAY_ON_DESKTOP" => "ПК",
            "PLAY_ON_PLAYSTATION" => "PlayStation",
            "PLAY_ON_XBOX" => "Xbox",
            "PLAY_ON_SWITCH" | "PLAY_ON_NINTENDO" => "Nintendo",
            "PLAY_ON_MOBILE" => "Телефон",
            _ if needs_all_tasks => return None,
            _ => continue,
        };
        let seconds = value["target"].as_u64().filter(|seconds| *seconds > 0)?;
        tasks.push(Task {
            platform: platform.to_owned(),
            seconds,
        });
    }
    if tasks.is_empty() {
        return None;
    }
    tasks.sort_by_key(|task| task.platform != "ПК");
    let application = config["application"]["name"]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned);
    let game = [
        &config["messages"]["game_title"],
        &config["application"]["name"],
        &config["messages"]["quest_name"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .map(str::trim)
    .find(|text| !text.is_empty())?;
    let title = config["messages"]["quest_name"]
        .as_str()
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .unwrap_or(game);
    Some(Quest {
        id: entry["id"].as_str()?.to_owned(),
        game: game.to_owned(),
        title: title.to_owned(),
        application,
        orbs,
        starts: Some(starts),
        ends,
        tasks,
        needs_all_tasks,
        territory: region.and_then(parse_territory),
    })
}

fn parse_territory(region: &Value) -> Option<Territory> {
    let global = region["is_global"].as_bool()?;
    let rules = &region["regions"];
    let codes = |array: &Value| -> Vec<String> {
        array
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|code| if code == "UK" { "GB" } else { code }.to_owned())
            .collect()
    };
    let included = if rules.is_array() {
        codes(rules)
    } else {
        codes(&rules["include"])
    };
    if !(rules.is_array() || rules.is_object()) || (!global && included.is_empty()) {
        return None;
    }
    Some(Territory {
        global,
        included,
        excluded: codes(&rules["exclude"]),
    })
}

fn save_cache(snapshot: &Snapshot) -> Result<(), Box<dyn std::error::Error>> {
    let folder = data_directory()?;
    fs::create_dir_all(&folder)?;
    let mut file = tempfile::NamedTempFile::new_in(&folder)?;
    serde_json::to_writer(&mut file, snapshot)?;
    file.as_file().sync_all()?;
    file.persist(folder.join(CACHE))?;
    Ok(())
}

#[cfg(windows)]
fn read_region() -> String {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    let code: String = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\DiscordQuestRunner")
        .and_then(|key| key.get_value("QuestRegion"))
        .unwrap_or_default();
    if code == "UK" { "GB".to_owned() } else { code }
}

#[cfg(windows)]
fn save_region(code: &str) -> bool {
    use winreg::{RegKey, enums::HKEY_CURRENT_USER};
    RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey("Software\\DiscordQuestRunner")
        .and_then(|(key, _)| key.set_value("QuestRegion", &code))
        .is_ok()
}

#[cfg(not(windows))]
fn read_region() -> String {
    String::new()
}

#[cfg(not(windows))]
fn save_region(_code: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suppresses_duplicate_quest_subtitles() {
        assert!(is_duplicate_subtitle(
            "ARKHERON Early Access (FREE)",
            "ARKHERON Early Access"
        ));
        assert!(is_duplicate_subtitle(
            "Untitled Boxing Game on Roblox",
            "Untitled Boxing Game"
        ));
        assert!(!is_duplicate_subtitle(
            "Arknights: Endfield",
            "Version Update: Kay"
        ));
    }

    #[test]
    fn formats_deadline_without_seconds() {
        let now = Utc::now();
        let starts = now - ChronoDuration::days(2);
        let ends = now + ChronoDuration::hours(14) + ChronoDuration::minutes(35);
        let (frac, label_en, soon) = deadline_progress(Some(starts), ends, now, Lang::En);
        assert!(frac > 0.1 && frac < 0.5);
        assert_eq!(label_en, "Ends in: 14h 35m");
        let (_, label_ru, _) = deadline_progress(Some(starts), ends, now, Lang::Ru);
        assert_eq!(label_ru, "До конца квеста: 14 ч 35 мин");
        assert!(soon);
    }
}
