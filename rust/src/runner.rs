use crate::{ACCENT, BORDER, MUTED, SURFACE, data_directory, games::GameEntry, i18n::Lang};
use eframe::egui::{self, Align, Color32, Frame, Layout, Margin, ProgressBar, RichText, TextEdit, Vec2};
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, Instant},
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const DEFAULT_SECONDS: u64 = 16 * 60;
const COMPLETED_FILE: &str = "rust-completed.json";
const GREEN: Color32 = Color32::from_rgb(87, 242, 135);
const DANGER: Color32 = Color32::from_rgb(218, 55, 60);
const RUNNING_BLUE: Color32 = Color32::from_rgb(88, 101, 242);

pub(crate) enum RunnerAction {
    None,
    OpenCatalog,
}

#[derive(Clone, Copy)]
pub(crate) struct QuestProgressSnapshot {
    pub(crate) progress: f32,
    pub(crate) remaining_secs: u64,
    pub(crate) total_secs: u64,
    pub(crate) is_running: bool,
    pub(crate) is_completed: bool,
}

struct RunningJob {
    id: u64,
    entry: GameEntry,
    target_exe: PathBuf,
    quest_id: Option<String>,
    duration_seconds: u64,
    child: Child,
    started_at: Instant,
    total: Duration,
}

impl RunningJob {
    fn snapshot(&self) -> (u64, f32) {
        let total_secs = self.total.as_secs().max(1);
        let elapsed = self.started_at.elapsed().min(self.total);
        let rem = self.total.saturating_sub(elapsed).as_secs();
        let pct = (elapsed.as_secs_f32() / total_secs as f32).clamp(0.0, 1.0);
        (rem, pct)
    }
}

pub(crate) struct QuestRunner {
    selected: Option<GameEntry>,
    missing_game_mode: bool,
    custom_exe: String,
    duration_seconds: u64,
    pending_quest_id: Option<String>,
    quest_note: Option<String>,
    feedback: Option<(bool, String)>,
    next_job_id: u64,
    active_jobs: Vec<RunningJob>,
    completed_quests: HashSet<String>,
}

impl QuestRunner {
    pub(crate) fn new(default_game: Option<GameEntry>) -> Self {
        Self {
            selected: default_game,
            missing_game_mode: false,
            custom_exe: String::new(),
            duration_seconds: DEFAULT_SECONDS,
            pending_quest_id: None,
            quest_note: None,
            feedback: None,
            next_job_id: 1,
            active_jobs: Vec::new(),
            completed_quests: load_completed_quests(),
        }
    }

    pub(crate) fn running_count(&self) -> usize {
        self.active_jobs.len()
    }

    pub(crate) fn is_running(&self) -> bool {
        !self.active_jobs.is_empty()
    }

    pub(crate) fn is_quest_completed(&self, quest_id: &str) -> bool {
        self.completed_quests.contains(quest_id)
    }

    pub(crate) fn set_quest_completed(&mut self, quest_id: &str, completed: bool) {
        if completed {
            self.completed_quests.insert(quest_id.to_owned());
        } else {
            self.completed_quests.remove(quest_id);
        }
        save_completed_quests(&self.completed_quests);
    }

    pub(crate) fn clear_completed_quests(&mut self) {
        if !self.completed_quests.is_empty() {
            self.completed_quests.clear();
            save_completed_quests(&self.completed_quests);
        }
    }

    pub(crate) fn progress_for_quest(&self, quest_id: &str) -> Option<QuestProgressSnapshot> {
        if let Some(job) = self
            .active_jobs
            .iter()
            .find(|job| job.quest_id.as_deref() == Some(quest_id))
        {
            let (remaining_secs, progress) = job.snapshot();
            return Some(QuestProgressSnapshot {
                progress,
                remaining_secs,
                total_secs: job.duration_seconds,
                is_running: true,
                is_completed: self.completed_quests.contains(quest_id),
            });
        }
        if self.completed_quests.contains(quest_id) {
            return Some(QuestProgressSnapshot {
                progress: 1.0,
                remaining_secs: 0,
                total_secs: 0,
                is_running: false,
                is_completed: true,
            });
        }
        None
    }

    pub(crate) fn select_catalog_game(
        &mut self,
        entry: GameEntry,
        recommended_seconds: Option<u64>,
        quest_id: Option<String>,
        quest_label: Option<String>,
    ) {
        self.missing_game_mode = false;
        self.selected = Some(entry);
        self.pending_quest_id = quest_id;
        self.quest_note = quest_label;
        if let Some(secs) = recommended_seconds {
            self.duration_seconds = clamp_duration(secs);
        }
        self.feedback = None;
    }

    pub(crate) fn prepare_missing_quest_game(
        &mut self,
        quest_id: String,
        quest_label: String,
        recommended_seconds: Option<u64>,
        lang: Lang,
    ) {
        self.missing_game_mode = true;
        self.custom_exe.clear();
        self.pending_quest_id = Some(quest_id);
        self.quest_note = Some(quest_label);
        if let Some(secs) = recommended_seconds {
            self.duration_seconds = clamp_duration(secs);
        }
        self.feedback = Some((
            false,
            lang.pick(
                "Game not found in catalog — pick it in Games or enter its .exe name.",
                "Игра не найдена в каталоге — выберите её в «Игры» или введите имя .exe.",
            )
            .to_owned(),
        ));
    }

    pub(crate) fn start_for_quest(
        &mut self,
        entry: GameEntry,
        quest_id: String,
        duration_seconds: u64,
        ctx: &egui::Context,
        lang: Lang,
    ) -> Result<(), String> {
        let secs = clamp_duration(duration_seconds);
        self.spawn_job(entry, Some(quest_id), secs, ctx, lang)
    }

    pub(crate) fn stop_quest(&mut self, quest_id: &str) {
        let mut idx = 0;
        while idx < self.active_jobs.len() {
            if self.active_jobs[idx].quest_id.as_deref() == Some(quest_id) {
                let mut job = self.active_jobs.remove(idx);
                terminate_process(&mut job.child);
            } else {
                idx += 1;
            }
        }
    }

    pub(crate) fn tick(&mut self, ctx: &egui::Context, lang: Lang) {
        let mut newly_completed = Vec::new();
        let mut idx = 0;

        while idx < self.active_jobs.len() {
            let job = &mut self.active_jobs[idx];
            if job.started_at.elapsed() >= job.total {
                let mut finished = self.active_jobs.remove(idx);
                terminate_process(&mut finished.child);
                if let Some(qid) = finished.quest_id {
                    newly_completed.push(qid);
                }
                let msg = match lang {
                    Lang::En => format!("Done: \"{}\" finished.", finished.entry.title),
                    Lang::Ru => format!("Готово: «{}» завершена.", finished.entry.title),
                };
                self.feedback = Some((true, msg));
            } else if matches!(job.child.try_wait(), Ok(Some(_))) {
                let closed = self.active_jobs.remove(idx);
                let msg = match lang {
                    Lang::En => format!(
                        "Window for \"{}\" was closed before timer ended.",
                        closed.entry.title
                    ),
                    Lang::Ru => format!(
                        "Окно игры «{}» было закрыто до окончания таймера.",
                        closed.entry.title
                    ),
                };
                self.feedback = Some((false, msg));
            } else {
                idx += 1;
            }
        }

        if !newly_completed.is_empty() {
            for qid in newly_completed {
                self.completed_quests.insert(qid);
            }
            save_completed_quests(&self.completed_quests);
        }

        if !self.active_jobs.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    pub(crate) fn stop_all(&mut self) {
        for mut job in self.active_jobs.drain(..) {
            terminate_process(&mut job.child);
        }
    }

    pub(crate) fn show_banner(&mut self, ui: &mut egui::Ui, lang: Lang) -> bool {
        if self.active_jobs.is_empty() {
            return false;
        }
        let min_remaining = self
            .active_jobs
            .iter()
            .map(|job| job.snapshot().0)
            .min()
            .unwrap_or(0);
        let text = match lang {
            Lang::En => {
                if self.active_jobs.len() == 1 {
                    format!(
                        "▶ Running: {} · {} left",
                        self.active_jobs[0].entry.title,
                        format_clock(min_remaining)
                    )
                } else {
                    format!(
                        "▶ Running games: {} · next in {}",
                        self.active_jobs.len(),
                        format_clock(min_remaining)
                    )
                }
            }
            Lang::Ru => {
                if self.active_jobs.len() == 1 {
                    format!(
                        "▶ Запущена: {} · осталось {}",
                        self.active_jobs[0].entry.title,
                        format_clock(min_remaining)
                    )
                } else {
                    format!(
                        "▶ Запущено игр: {} · ближайшая через {}",
                        self.active_jobs.len(),
                        format_clock(min_remaining)
                    )
                }
            }
        };

        let mut open_runner = false;
        let mut stop_clicked = false;
        Frame::new()
            .fill(SURFACE)
            .stroke(egui::Stroke::new(1.0_f32, RUNNING_BLUE))
            .corner_radius(6)
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(text).color(ACCENT).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(lang.pick("Stop all", "Остановить все")).clicked() {
                            stop_clicked = true;
                        }
                        if ui.button(lang.pick("Launch", "Запуск")).clicked() {
                            open_runner = true;
                        }
                    });
                });
            });
        if stop_clicked {
            self.stop_all();
        }
        open_runner
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, lang: Lang) -> RunnerAction {
        let mut action = RunnerAction::None;

        ui.horizontal(|ui| {
            ui.heading(RichText::new(lang.pick("Launch", "Запуск")).size(30.0).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !self.is_running(),
                        egui::Button::new(lang.pick("Remove temp files", "Удалить временные файлы")),
                    )
                    .on_hover_text(lang.pick(
                        "Deletes temporary cmd.exe copies from the fake_games folder",
                        "Удаляет временные копии cmd.exe из папки fake_games",
                    ))
                    .clicked()
                {
                    self.clean_fake_games(lang);
                }
            });
        });

        Frame::new()
            .fill(SURFACE)
            .stroke(egui::Stroke::new(1.0_f32, BORDER))
            .corner_radius(8)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(entry) = &self.selected {
                        if !self.missing_game_mode {
                            ui.label(RichText::new(&entry.title).size(19.0).strong());
                        }
                    } else if !self.missing_game_mode {
                        ui.label(
                            RichText::new(lang.pick("No game selected", "Игра не выбрана"))
                                .size(17.0)
                                .color(MUTED),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(lang.pick("Choose game", "Выбрать игру")).clicked() {
                            action = RunnerAction::OpenCatalog;
                        }
                    });
                });

                if self.missing_game_mode {
                    ui.add(
                        TextEdit::singleline(&mut self.custom_exe)
                            .hint_text(lang.pick(
                                "Executable name (e.g. game.exe)",
                                "Имя .exe файла (например, game.exe)",
                            ))
                            .desired_width(ui.available_width()),
                    );
                }

                if let Some(quest) = &self.quest_note {
                    ui.label(RichText::new(quest).color(MUTED));
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(lang.pick("Duration:", "Время:")).color(MUTED));
                    if ui.button(lang.pick("−1 min", "−1 мин")).clicked() {
                        self.duration_seconds =
                            clamp_duration(self.duration_seconds.saturating_sub(60));
                    }
                    ui.label(RichText::new(format_clock(self.duration_seconds)).strong());
                    if ui.button(lang.pick("+1 min", "+1 мин")).clicked() {
                        self.duration_seconds =
                            clamp_duration(self.duration_seconds.saturating_add(60));
                    }
                    if ui.button(lang.pick("16 min", "16 мин")).clicked() {
                        self.duration_seconds = 16 * 60;
                    }
                    if ui.button(lang.pick("31 min", "31 мин")).clicked() {
                        self.duration_seconds = 31 * 60;
                    }
                });

                ui.add_space(10.0);
                let clock = format_clock(self.duration_seconds);
                let button_label = if self.active_jobs.is_empty() {
                    match lang {
                        Lang::En => format!("▶  Launch ({clock})"),
                        Lang::Ru => format!("▶  Запустить ({clock})"),
                    }
                } else {
                    match lang {
                        Lang::En => format!("▶  Launch another ({clock})"),
                        Lang::Ru => format!("▶  Запустить ещё ({clock})"),
                    }
                };
                let button = egui::Button::new(
                    RichText::new(button_label)
                        .size(16.0)
                        .strong()
                        .color(Color32::WHITE),
                )
                .fill(RUNNING_BLUE)
                .min_size(Vec2::new(ui.available_width(), 42.0));
                if ui.add(button).clicked() {
                    self.start_selected(ui.ctx(), lang);
                }

                if let Some((ok, msg)) = &self.feedback {
                    ui.add_space(6.0);
                    ui.label(RichText::new(msg).color(if *ok { GREEN } else { DANGER }));
                }
            });

        if !self.active_jobs.is_empty() {
            ui.add_space(10.0);
            let mut stop_id = None;
            for job in &self.active_jobs {
                let (rem, progress) = job.snapshot();
                Frame::new()
                    .fill(SURFACE)
                    .stroke(egui::Stroke::new(1.0_f32, RUNNING_BLUE))
                    .corner_radius(8)
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&job.entry.title).size(15.0).strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let stop_btn = egui::Button::new(
                                    RichText::new(lang.pick("⏹ Stop", "⏹ Стоп"))
                                        .color(Color32::WHITE),
                                )
                                .fill(DANGER);
                                if ui.add(stop_btn).clicked() {
                                    stop_id = Some(job.id);
                                }
                                ui.label(RichText::new(format_clock(rem)).color(ACCENT));
                            });
                        });
                        ui.add_space(4.0);
                        ui.add(
                            ProgressBar::new(progress)
                                .desired_height(6.0)
                                .fill(RUNNING_BLUE),
                        );
                    });
            }
            if let Some(id) = stop_id {
                if let Some(pos) = self.active_jobs.iter().position(|job| job.id == id) {
                    let mut job = self.active_jobs.remove(pos);
                    terminate_process(&mut job.child);
                }
            }
        }

        action
    }

    fn start_selected(&mut self, ctx: &egui::Context, lang: Lang) {
        let entry = if self.missing_game_mode {
            match GameEntry::custom(&self.custom_exe, lang) {
                Ok(entry) => entry,
                Err(err) => {
                    self.feedback = Some((false, err));
                    return;
                }
            }
        } else if let Some(entry) = self.selected.clone() {
            entry
        } else {
            self.feedback = Some((
                false,
                lang.pick("Select a game first.", "Сначала выберите игру.")
                    .to_owned(),
            ));
            return;
        };

        let quest_id = self.pending_quest_id.clone();
        let secs = self.duration_seconds;
        match self.spawn_job(entry, quest_id, secs, ctx, lang) {
            Ok(()) => self.feedback = None,
            Err(err) => self.feedback = Some((false, err)),
        }
    }

    fn spawn_job(
        &mut self,
        entry: GameEntry,
        quest_id: Option<String>,
        duration_seconds: u64,
        ctx: &egui::Context,
        lang: Lang,
    ) -> Result<(), String> {
        let base_dir = app_base_dir().map_err(|err| {
            format!(
                "{}: {err}",
                lang.pick(
                    "Could not determine app folder",
                    "Не удалось определить папку программы"
                )
            )
        })?;
        let target_dir = entry.fake_game_dir(&base_dir);
        let target_exe = target_dir.join(entry.exe_name());

        if self
            .active_jobs
            .iter()
            .any(|job| job.target_exe == target_exe)
        {
            return Err(match lang {
                Lang::En => format!("\"{}\" is already running.", entry.title),
                Lang::Ru => format!("Игра «{}» уже запущена.", entry.title),
            });
        }
        if let Some(qid) = &quest_id {
            if self
                .active_jobs
                .iter()
                .any(|job| job.quest_id.as_deref() == Some(qid))
            {
                return Err(lang
                    .pick(
                        "This quest is already running.",
                        "Этот квест уже выполняется.",
                    )
                    .to_owned());
            }
        }

        fs::create_dir_all(&target_dir).map_err(|err| {
            format!(
                "{}: {err}",
                lang.pick(
                    "Could not create game folder",
                    "Не удалось создать папку игры"
                )
            )
        })?;
        let comspec = resolve_comspec();
        fs::copy(&comspec, &target_exe).map_err(|err| {
            format!(
                "{}: {err}",
                lang.pick("Could not copy cmd.exe", "Не удалось скопировать cmd.exe")
            )
        })?;

        let child = spawn_fake_game(&target_exe, &entry.title, duration_seconds, lang).map_err(
            |err| {
                format!(
                    "{}: {err}",
                    lang.pick("Could not start process", "Не удалось запустить процесс")
                )
            },
        )?;

        let id = self.next_job_id;
        self.next_job_id += 1;
        self.active_jobs.push(RunningJob {
            id,
            entry,
            target_exe,
            quest_id,
            duration_seconds,
            child,
            started_at: Instant::now(),
            total: Duration::from_secs(duration_seconds),
        });
        ctx.request_repaint_after(Duration::from_millis(500));
        Ok(())
    }

    fn clean_fake_games(&mut self, lang: Lang) {
        if self.is_running() {
            self.feedback = Some((
                false,
                lang.pick(
                    "Stop running games first.",
                    "Сначала остановите запущенные игры.",
                )
                .to_owned(),
            ));
            return;
        }
        let Ok(base_dir) = app_base_dir() else {
            self.feedback = Some((
                false,
                lang.pick(
                    "Could not determine app folder.",
                    "Не удалось определить папку программы.",
                )
                .to_owned(),
            ));
            return;
        };
        let fake_dir = base_dir.join("fake_games");
        if !fake_dir.exists() {
            self.feedback = Some((
                true,
                lang.pick("Temp files are already clean.", "Временные файлы уже удалены.")
                    .to_owned(),
            ));
            return;
        }
        match fs::remove_dir_all(&fake_dir) {
            Ok(()) => {
                self.feedback = Some((
                    true,
                    lang.pick("Temp files removed.", "Временные файлы удалены.")
                        .to_owned(),
                ));
            }
            Err(err) => {
                self.feedback = Some((
                    false,
                    format!("{}: {err}", lang.pick("Delete error", "Ошибка удаления")),
                ));
            }
        }
    }
}

impl Drop for QuestRunner {
    fn drop(&mut self) {
        self.stop_all();
    }
}

fn clamp_duration(seconds: u64) -> u64 {
    seconds.clamp(60, 4 * 3600)
}

pub(crate) fn format_clock(total_seconds: u64) -> String {
    let mins = total_seconds / 60;
    let secs = total_seconds % 60;
    format!("{mins:02}:{secs:02}")
}

fn app_base_dir() -> io::Result<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            return Ok(parent.to_path_buf());
        }
    }
    std::env::current_dir()
}

fn resolve_comspec() -> PathBuf {
    std::env::var_os("COMSPEC")
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32\cmd.exe"))
}

fn spawn_fake_game(target_exe: &Path, title: &str, seconds: u64, lang: Lang) -> io::Result<Child> {
    let mut cmd = Command::new(target_exe);
    if let Some(dir) = target_exe.parent() {
        cmd.current_dir(dir);
    }
    cmd.env("DISCORD_QUEST_GAME_TITLE", title);
    let script = match lang {
        Lang::En => {
            let mins_label = if seconds % 60 == 0 {
                format!("{} min", seconds / 60)
            } else {
                format_clock(seconds)
            };
            format!(
                "/d /v:on /k \"chcp 65001 >nul & title !DISCORD_QUEST_GAME_TITLE! & echo [Discord Quest] !DISCORD_QUEST_GAME_TITLE! running... & echo Window will close in {mins_label} & timeout /t {seconds} /nobreak >nul & exit\""
            )
        }
        Lang::Ru => {
            let mins_label = if seconds % 60 == 0 {
                format!("{} мин.", seconds / 60)
            } else {
                format_clock(seconds)
            };
            format!(
                "/d /v:on /k \"chcp 65001 >nul & title !DISCORD_QUEST_GAME_TITLE! & echo [Discord Quest] !DISCORD_QUEST_GAME_TITLE! запущена... & echo Окно закроется через {mins_label} & timeout /t {seconds} /nobreak >nul & exit\""
            )
        }
    };
    #[cfg(windows)]
    cmd.raw_arg(&script);
    #[cfg(not(windows))]
    cmd.arg(&script);
    cmd.spawn()
}

fn terminate_process(child: &mut Child) {
    let pid = child.id();
    #[cfg(windows)]
    {
        let mut kill_cmd = Command::new("taskkill");
        kill_cmd
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW);
        let _ = kill_cmd.status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn load_completed_quests() -> HashSet<String> {
    let Ok(dir) = data_directory() else {
        return HashSet::new();
    };
    fs::read(dir.join(COMPLETED_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_completed_quests(completed: &HashSet<String>) {
    let Ok(dir) = data_directory() else {
        return;
    };
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let Ok(mut file) = tempfile::NamedTempFile::new_in(&dir) else {
        return;
    };
    if serde_json::to_writer(&mut file, completed).is_ok() {
        let _ = file.persist(dir.join(COMPLETED_FILE));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_clock_mm_ss() {
        assert_eq!(format_clock(0), "00:00");
        assert_eq!(format_clock(960), "16:00");
        assert_eq!(format_clock(65), "01:05");
    }

    #[test]
    fn builds_safe_fake_game_directory() {
        let entry = GameEntry {
            title: "World of Warcraft".to_owned(),
            exe_path: "_retail_\\wow.exe".to_owned(),
            is_custom: false,
        };
        let base = Path::new(r"C:\QuestApp");
        assert_eq!(
            entry.fake_game_dir(base),
            PathBuf::from(r"C:\QuestApp\fake_games\World of Warcraft\_retail_")
        );
        assert_eq!(entry.exe_name(), "wow.exe");
    }
}
