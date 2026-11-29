using System;
using System.Collections.Generic;
using System.Drawing;
using System.Globalization;
using System.Linq;
using System.Windows.Forms;
using Microsoft.Win32;

namespace DiscordQuest
{
    public partial class MainForm
    {
        private static readonly Color Canvas = Color.FromArgb(18, 20, 27);
        private static readonly Color Surface = Color.FromArgb(26, 29, 39);
        private static readonly Color Raised = Color.FromArgb(36, 40, 53);
        private static readonly Color Ink = Color.FromArgb(240, 242, 250);
        private static readonly Color Muted = Color.FromArgb(168, 177, 198);
        private static readonly Color Accent = Color.FromArgb(153, 170, 255);
        private static readonly Color AccentFill = Color.FromArgb(53, 65, 116);
        private const string SettingsKey = @"Software\DiscordQuestRunner";

        private Panel questPage;
        private Panel runnerPage;
        private Panel settingsPage;
        private Button questsNav;
        private Button runnerNav;
        private Button settingsNav;
        private Button refreshQuests;
        private Label questRegion;
        private Label questStatus;
        private Label questDetails;
        private Label regionStatus;
        private ComboBox regionPicker;
        private DataGridView questGrid;
        private List<OrbQuest> quests;
        private bool loadingQuests;
        private bool updatingGrid;
        private string regionCode = "";

        private Panel CreateWorkspace()
        {
            BackColor = Canvas;
            ForeColor = Ink;
            Font = new Font("Segoe UI", 10);
            AutoScaleMode = AutoScaleMode.Dpi;
            ClientSize = new Size(1020, 650);
            MinimumSize = new Size(880, 630);
            StartPosition = FormStartPosition.CenterScreen;

            var sidebar = new Panel { BackColor = Surface, Bounds = new Rectangle(0, 0, 190, 650),
                Anchor = AnchorStyles.Top | AnchorStyles.Bottom | AnchorStyles.Left };
            Controls.Add(sidebar);
            sidebar.Controls.Add(TextLabel("Discord\nQuest Runner", 20, 24, 150, 68, 16, Ink, true));
            var pages = new Panel { Bounds = new Rectangle(190, 0, 830, 650),
                Anchor = AnchorStyles.Top | AnchorStyles.Bottom | AnchorStyles.Left | AnchorStyles.Right };
            Controls.Add(pages);
            questPage = new Panel { Size = pages.ClientSize, Dock = DockStyle.Fill, Visible = false };
            runnerPage = new Panel { Size = pages.ClientSize, Dock = DockStyle.Fill, Visible = false };
            settingsPage = new Panel { Size = pages.ClientSize, Dock = DockStyle.Fill, Visible = false };
            pages.Controls.AddRange(new Control[] { questPage, runnerPage, settingsPage });

            questsNav = NavButton(sidebar, "Квесты", 112, questPage);
            runnerNav = NavButton(sidebar, "Запуск", 158, runnerPage);
            settingsNav = NavButton(sidebar, "Настройки", 204, settingsPage);
            BuildQuestPage();
            BuildSettingsPage();
            ShowScreen(questPage);
            Shown += async (sender, args) => await RefreshQuestsAsync();
            return runnerPage;
        }

        private Button NavButton(Panel sidebar, string label, int top, Panel page)
        {
            var button = ActionButton(label, new Rectangle(12, top, 166, 39), false);
            button.TextAlign = ContentAlignment.MiddleLeft;
            button.Padding = new Padding(10, 0, 0, 0);
            button.Click += (sender, args) => ShowScreen(page);
            sidebar.Controls.Add(button);
            return button;
        }

        private void ShowScreen(Panel page)
        {
            questPage.Visible = page == questPage;
            runnerPage.Visible = page == runnerPage;
            settingsPage.Visible = page == settingsPage;
            page.BringToFront();
            questsNav.BackColor = page == questPage ? AccentFill : Surface;
            runnerNav.BackColor = page == runnerPage ? AccentFill : Surface;
            settingsNav.BackColor = page == settingsPage ? AccentFill : Surface;
        }

        private void BuildQuestPage()
        {
            questPage.Controls.Add(TextLabel("Квесты за Orbs", 24, 22, 440, 44, 24, Ink, true));
            questRegion = TextLabel("", 25, 70, 510, 24, 10, Muted);
            questPage.Controls.Add(questRegion);

            refreshQuests = ActionButton("Обновить", new Rectangle(659, 30, 146, 36), true);
            refreshQuests.Anchor = AnchorStyles.Top | AnchorStyles.Right;
            refreshQuests.Click += async (sender, args) => await RefreshQuestsAsync();
            questPage.Controls.Add(refreshQuests);

            questGrid = new DataGridView
            {
                Bounds = new Rectangle(24, 112, 781, 414),
                Anchor = AnchorStyles.Top | AnchorStyles.Bottom | AnchorStyles.Left | AnchorStyles.Right,
                BackgroundColor = Surface,
                BorderStyle = BorderStyle.None,
                GridColor = Raised,
                CellBorderStyle = DataGridViewCellBorderStyle.SingleHorizontal,
                ColumnHeadersBorderStyle = DataGridViewHeaderBorderStyle.None,
                EnableHeadersVisualStyles = false,
                RowHeadersVisible = false,
                ColumnHeadersHeight = 39,
                ColumnHeadersHeightSizeMode = DataGridViewColumnHeadersHeightSizeMode.DisableResizing,
                ReadOnly = true,
                AllowUserToAddRows = false,
                AllowUserToDeleteRows = false,
                AllowUserToResizeRows = false,
                MultiSelect = false,
                SelectionMode = DataGridViewSelectionMode.FullRowSelect,
                AutoSizeRowsMode = DataGridViewAutoSizeRowsMode.AllCells
            };
            questGrid.ColumnHeadersDefaultCellStyle = new DataGridViewCellStyle
            {
                BackColor = Raised, ForeColor = Muted, Padding = new Padding(9, 4, 5, 4)
            };
            questGrid.DefaultCellStyle = new DataGridViewCellStyle
            {
                BackColor = Surface, ForeColor = Ink, SelectionBackColor = AccentFill,
                SelectionForeColor = Ink, Padding = new Padding(9, 7, 5, 7),
                WrapMode = DataGridViewTriState.True
            };
            questGrid.AlternatingRowsDefaultCellStyle.BackColor = Color.FromArgb(29, 32, 43);
            AddColumn("Игра / квест", 140, 47);
            AddColumn("Orbs", 72, 0).DefaultCellStyle.ForeColor = Accent;
            AddColumn("Условие", 135, 53);
            AddColumn("До", 116, 0);
            questGrid.SelectionChanged += (sender, args) => SelectQuest();
            questPage.Controls.Add(questGrid);

            questDetails = TextLabel("", 24, 534, 780, 58, 10, Ink);
            questDetails.Anchor = AnchorStyles.Bottom | AnchorStyles.Left | AnchorStyles.Right;
            questPage.Controls.Add(questDetails);
            questStatus = TextLabel("", 24, 603, 780, 26, 9, Muted);
            questStatus.Anchor = AnchorStyles.Bottom | AnchorStyles.Left | AnchorStyles.Right;
            questPage.Controls.Add(questStatus);
        }

        private DataGridViewTextBoxColumn AddColumn(string title, int width, int weight)
        {
            var column = new DataGridViewTextBoxColumn
            {
                HeaderText = title, MinimumWidth = width, Width = width,
                AutoSizeMode = weight == 0 ? DataGridViewAutoSizeColumnMode.None : DataGridViewAutoSizeColumnMode.Fill,
                SortMode = DataGridViewColumnSortMode.NotSortable
            };
            if (weight > 0) column.FillWeight = weight;
            questGrid.Columns.Add(column);
            return column;
        }

        private void BuildSettingsPage()
        {
            settingsPage.Controls.Add(TextLabel("Настройки", 24, 22, 450, 44, 24, Ink, true));
            var card = new Panel { Bounds = new Rectangle(24, 112, 530, 202), BackColor = Surface };
            settingsPage.Controls.Add(card);
            card.Controls.Add(TextLabel("Регион квестов", 20, 17, 470, 30, 14, Ink, true));
            card.Controls.Add(TextLabel("Выбери страну, в которой пользуешься Discord.", 20, 52, 480, 24, 10, Muted));
            regionPicker = new ComboBox
            {
                DropDownStyle = ComboBoxStyle.DropDownList, BackColor = Raised, ForeColor = Ink,
                FlatStyle = FlatStyle.Flat, Bounds = new Rectangle(20, 89, 486, 30),
                AccessibleName = "Регион квестов"
            };
            regionPicker.Items.Add(new RegionOption("", "Только международные"));
            var countries = CultureInfo.GetCultures(CultureTypes.SpecificCultures)
                .Select(culture => new RegionInfo(culture.Name))
                .Where(region => region.TwoLetterISORegionName.Length == 2)
                .GroupBy(region => region.TwoLetterISORegionName)
                .Select(group => group.First()).OrderBy(region => region.DisplayName);
            foreach (RegionInfo country in countries)
            {
                string code = country.TwoLetterISORegionName;
                regionPicker.Items.Add(new RegionOption(code, country.DisplayName + " (" + code + ")"));
            }
            try
            {
                using (RegistryKey key = Registry.CurrentUser.OpenSubKey(SettingsKey))
                {
                    if (key != null) regionCode = key.GetValue("QuestRegion", "") as string ?? "";
                }
            }
            catch (Exception)
            {
                regionCode = "";
            }
            int index = regionPicker.Items.Cast<RegionOption>().ToList().FindIndex(region => region.Code == regionCode);
            regionPicker.SelectedIndex = Math.Max(index, 0);
            regionCode = ((RegionOption)regionPicker.SelectedItem).Code;
            regionPicker.SelectedIndexChanged += (sender, args) => ChangeRegion();
            card.Controls.Add(regionPicker);
            regionStatus = TextLabel("Выбор применяется сразу.", 20, 136, 486, 38, 10, Muted);
            card.Controls.Add(regionStatus);
            UpdateRegionLabel();
        }

        private void ChangeRegion()
        {
            var region = (RegionOption)regionPicker.SelectedItem;
            regionCode = region.Code;
            try
            {
                using (RegistryKey key = Registry.CurrentUser.CreateSubKey(SettingsKey))
                {
                    key.SetValue("QuestRegion", regionCode);
                }
                regionStatus.Text = "Регион сохранён.";
            }
            catch (Exception)
            {
                regionStatus.Text = "Не удалось сохранить регион. Выбор действует до закрытия.";
            }
            UpdateRegionLabel();
            ShowQuests();
        }

        private void UpdateRegionLabel()
        {
            var region = (RegionOption)regionPicker.SelectedItem;
            questRegion.Text = "Регион · " + region.Label;
        }

        private async System.Threading.Tasks.Task RefreshQuestsAsync()
        {
            if (loadingQuests) return;
            loadingQuests = true;
            refreshQuests.Enabled = false;
            questStatus.Text = "Загружаю квесты…";
            try
            {
                List<OrbQuest> latest = await QuestFeed.LoadAsync();
                if (IsDisposed) return;
                quests = latest;
                ShowQuests();
                questStatus.Text = "Обновлено в " + DateTime.Now.ToString("HH:mm") + " · Данные стороннего каталога";
            }
            catch (Exception)
            {
                if (IsDisposed) return;
                ShowQuests();
                questStatus.Text = quests == null ? "Не удалось загрузить квесты. Нажми «Обновить»." :
                    "Не удалось обновить. Показаны последние загруженные данные.";
            }
            finally
            {
                loadingQuests = false;
                if (!IsDisposed) refreshQuests.Enabled = true;
            }
        }

        private void ShowQuests()
        {
            updatingGrid = true;
            try
            {
                questGrid.Rows.Clear();
                if (quests != null)
                {
                    DateTimeOffset now = DateTimeOffset.UtcNow;
                    var visibleQuests = quests.Where(quest => quest.Ends > now &&
                        (!quest.RegionKnown || quest.MatchesRegion(regionCode))).OrderByDescending(quest => quest.RegionKnown);
                    foreach (OrbQuest quest in visibleQuests)
                    {
                        DateTimeOffset localEnd = quest.Ends.ToLocalTime();
                        string title = quest.DesktopPlay && quest.Game != quest.Title ? quest.Game + "\n" + quest.Title : quest.Title;
                        string requirement = quest.RegionKnown ? quest.Requirement :
                            quest.Requirement + "\nРегион не подтверждён";
                        int row = questGrid.Rows.Add(title, quest.Orbs, requirement, localEnd.ToString("dd.MM.yyyy\nHH:mm"));
                        questGrid.Rows[row].Tag = quest;
                    }
                }
                questGrid.ClearSelection();
            }
            finally
            {
                updatingGrid = false;
            }
            SelectQuest();
        }

        private void SelectQuest()
        {
            if (updatingGrid || cbGame == null) return;
            var selected = questGrid.SelectedRows.Count == 0 ? null : questGrid.SelectedRows[0].Tag as OrbQuest;
            if (selected == null)
            {
                questDetails.Text = quests != null && questGrid.Rows.Count == 0 ? "В каталоге нет активных квестов за Orbs для этого региона." : "";
                return;
            }
            if (!selected.DesktopPlay)
            {
                questDetails.Text = selected.Title;
                return;
            }
            var matches = cbGame.Items.Cast<Preset>();
            Preset game = matches.FirstOrDefault(preset => string.Equals(preset.Title, selected.Application, StringComparison.OrdinalIgnoreCase))
                ?? matches.FirstOrDefault(preset => string.Equals(preset.Title, selected.Game, StringComparison.OrdinalIgnoreCase));
            if (game == null)
            {
                questDetails.Text = "Игры нет в списке запуска. Список можно обновить на вкладке «Запуск».";
                return;
            }
            if (isRunning)
            {
                questDetails.Text = "Сейчас идёт запуск другой игры.";
                return;
            }
            cbGame.SelectedItem = game;
            questDetails.Text = game.Title + " выбрана на вкладке «Запуск».";
        }

        private static Label TextLabel(string text, int left, int top, int width, int height, int size, Color color, bool bold = false)
        {
            return new Label
            {
                Text = text, Bounds = new Rectangle(left, top, width, height), ForeColor = color,
                UseMnemonic = false, Font = new Font("Segoe UI", size, bold ? FontStyle.Bold : FontStyle.Regular)
            };
        }

        private static Button ActionButton(string text, Rectangle bounds, bool primary)
        {
            var button = new Button
            {
                Text = text, Bounds = bounds, BackColor = primary ? AccentFill : Raised,
                ForeColor = Ink, FlatStyle = FlatStyle.Flat, Cursor = Cursors.Hand, UseMnemonic = false
            };
            button.FlatAppearance.BorderSize = 0;
            button.FlatAppearance.MouseOverBackColor = primary ? Color.FromArgb(65, 79, 137) : Color.FromArgb(44, 49, 65);
            return button;
        }

        private sealed class RegionOption
        {
            public readonly string Code;
            public readonly string Label;
            public RegionOption(string code, string label) { Code = code; Label = label; }
            public override string ToString() { return Label; }
        }
    }
}
