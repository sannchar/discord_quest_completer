#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod games;
mod i18n;
mod quests;
mod runner;

use eframe::egui::{self, Color32, Frame, Margin, RichText, Vec2};
use games::GameSearch;
use i18n::Lang;
use quests::{QuestAction, QuestList};
use runner::{QuestRunner, RunnerAction};
use serde::de::DeserializeOwned;
use std::{
    io::{self, Read},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

pub(crate) const CANVAS: Color32 = Color32::from_rgb(18, 20, 28);
pub(crate) const SURFACE: Color32 = Color32::from_rgb(27, 31, 43);
pub(crate) const BORDER: Color32 = Color32::from_rgb(47, 53, 72);
pub(crate) const MUTED: Color32 = Color32::from_rgb(174, 185, 207);
pub(crate) const ACCENT: Color32 = Color32::from_rgb(159, 174, 255);
const ICON_RGBA: &[u8] = include_bytes!("../assets/icon.rgba");

fn main() -> eframe::Result {
    let icon = Arc::new(egui::IconData {
        rgba: ICON_RGBA.to_vec(),
        width: 256,
        height: 256,
    });
    eframe::run_native(
        "Discord Quest Runner",
        eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_inner_size([875.0, 680.0])
                .with_min_inner_size([515.0, 420.0])
                .with_icon(icon),
            ..Default::default()
        },
        Box::new(|cc| {
            let mut style = (*cc.egui_ctx.style()).clone();
            style.visuals = egui::Visuals::dark();
            style.visuals.extreme_bg_color = SURFACE;
            style.visuals.widgets.inactive.weak_bg_fill = SURFACE;
            style.visuals.widgets.hovered.weak_bg_fill = BORDER;
            style.spacing.item_spacing = Vec2::new(9.0, 9.0);
            cc.egui_ctx.set_style(style);

            let games = GameSearch::load(&cc.egui_ctx);
            let default_game = games.default_entry();
            Ok(Box::new(App {
                games,
                quests: QuestList::load(&cc.egui_ctx),
                runner: QuestRunner::new(default_game),
                tab: Tab::Quests,
                lang: Lang::load(),
                lang_save_error: false,
                notice: String::new(),
            }))
        }),
    )
}

#[derive(PartialEq, Eq)]
enum Tab {
    Quests,
    Runner,
    Games,
    Settings,
}

struct App {
    games: GameSearch,
    quests: QuestList,
    runner: QuestRunner,
    tab: Tab,
    lang: Lang,
    lang_save_error: bool,
    notice: String,
}

impl App {
    fn show_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading(
            RichText::new(self.lang.pick("Settings", "Настройки"))
                .size(30.0)
                .strong(),
        );
        Frame::new()
            .fill(SURFACE)
            .stroke(egui::Stroke::new(1.0_f32, BORDER))
            .corner_radius(8)
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(self.lang.pick("Language", "Язык"))
                        .size(17.0)
                        .strong(),
                );
                ui.label(
                    RichText::new(self.lang.pick(
                        "Choose the interface language.",
                        "Выберите язык интерфейса.",
                    ))
                    .color(MUTED),
                );
                ui.add_space(4.0);
                let mut selected = self.lang;
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut selected, Lang::En, "English");
                    ui.selectable_value(&mut selected, Lang::Ru, "Русский");
                });
                if selected != self.lang {
                    self.lang = selected;
                    self.lang_save_error = !selected.save();
                }
                if self.lang_save_error {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(self.lang.pick(
                            "Language applies until exit. Could not save selection.",
                            "Язык действует до закрытия программы. Сохранить выбор не удалось.",
                        ))
                        .color(MUTED),
                    );
                }
            });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.games.poll_refresh();
        self.runner.tick(ctx, self.lang);

        egui::CentralPanel::default()
            .frame(Frame::new().fill(CANVAS).inner_margin(Margin::same(22)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.tab,
                        Tab::Quests,
                        self.lang.pick("Quests", "Квесты"),
                    );
                    let running = self.runner.running_count();
                    let runner_label = if running > 0 {
                        match self.lang {
                            Lang::En => format!("Launch ({running})"),
                            Lang::Ru => format!("Запуск ({running})"),
                        }
                    } else {
                        self.lang.pick("Launch", "Запуск").to_owned()
                    };
                    ui.selectable_value(&mut self.tab, Tab::Runner, runner_label);
                    ui.selectable_value(
                        &mut self.tab,
                        Tab::Games,
                        self.lang.pick("Games", "Игры"),
                    );
                    ui.selectable_value(
                        &mut self.tab,
                        Tab::Settings,
                        self.lang.pick("Settings", "Настройки"),
                    );
                });
                ui.separator();

                if self.tab != Tab::Runner && self.runner.show_banner(ui, self.lang) {
                    self.tab = Tab::Runner;
                }

                if !self.notice.is_empty() && self.tab == Tab::Quests {
                    ui.label(egui::RichText::new(&self.notice).color(ACCENT));
                }

                match self.tab {
                    Tab::Quests => match self.quests.show(ui, &self.runner, self.lang) {
                        QuestAction::None => {}
                        QuestAction::RefreshResetCompleted => {
                            self.notice.clear();
                            self.runner.clear_completed_quests();
                        }
                        QuestAction::SetCompleted { id, completed } => {
                            self.runner.set_quest_completed(&id, completed);
                        }
                        QuestAction::Stop(quest_id) => {
                            self.runner.stop_quest(&quest_id);
                        }
                        QuestAction::Launch(selection) => {
                            self.notice.clear();
                            let recommended_secs = selection.pc_seconds.saturating_add(60);
                            if let Some(entry) = self.games.find_for_quest(
                                &selection.game,
                                &selection.title,
                                selection.application.as_deref(),
                            ) {
                                if let Err(err) = self.runner.start_for_quest(
                                    entry,
                                    selection.id,
                                    recommended_secs,
                                    ctx,
                                    self.lang,
                                ) {
                                    self.notice = err;
                                }
                            } else {
                                let label = if selection.title != selection.game {
                                    format!("{} — {}", selection.game, selection.title)
                                } else {
                                    selection.game.clone()
                                };
                                self.games.set_query(&selection.game);
                                self.runner.prepare_missing_quest_game(
                                    selection.id,
                                    label,
                                    Some(recommended_secs),
                                    self.lang,
                                );
                                self.tab = Tab::Runner;
                            }
                        }
                        QuestAction::Configure(selection) => {
                            self.notice.clear();
                            let recommended_secs = selection.pc_seconds.saturating_add(60);
                            let label = if selection.title != selection.game {
                                format!("{} — {}", selection.game, selection.title)
                            } else {
                                selection.game.clone()
                            };
                            if let Some(entry) = self.games.find_for_quest(
                                &selection.game,
                                &selection.title,
                                selection.application.as_deref(),
                            ) {
                                self.runner.select_catalog_game(
                                    entry,
                                    Some(recommended_secs),
                                    Some(selection.id),
                                    Some(label),
                                );
                            } else {
                                self.games.set_query(&selection.game);
                                self.runner.prepare_missing_quest_game(
                                    selection.id,
                                    label,
                                    Some(recommended_secs),
                                    self.lang,
                                );
                            }
                            self.tab = Tab::Runner;
                        }
                    },
                    Tab::Runner => {
                        if matches!(self.runner.show(ui, self.lang), RunnerAction::OpenCatalog) {
                            self.tab = Tab::Games;
                        }
                    }
                    Tab::Games => {
                        if let Some(entry) = self.games.show(ui, self.lang) {
                            self.runner.select_catalog_game(entry, None, None, None);
                            self.tab = Tab::Runner;
                        }
                    }
                    Tab::Settings => self.show_settings(ui),
                }
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.runner.stop_all();
    }
}

pub(crate) fn data_directory() -> io::Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA"))?;
    Ok(PathBuf::from(local).join("DiscordQuestRunner"))
}

pub(crate) fn download_json<T: DeserializeOwned>(url: &str) -> Result<T, String> {
    const MAX_BYTES: u64 = 16 * 1024 * 1024;
    let tls = native_tls::TlsConnector::new().map_err(|error| error.to_string())?;
    let agent = ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .try_proxy_from_env(true)
        .user_agent("Mozilla/5.0")
        .redirects(0)
        .timeout(Duration::from_secs(20))
        .build();
    let response = agent
        .get(url)
        .set("Accept", "application/json")
        .call()
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Response is too large".to_owned());
    }
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}
