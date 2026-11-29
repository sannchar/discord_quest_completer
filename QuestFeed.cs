using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Net;
using System.Threading.Tasks;
using System.Web.Script.Serialization;

namespace DiscordQuest
{
    internal sealed class OrbQuest
    {
        public string Title;
        public string Game;
        public string Application;
        public int Orbs;
        public string Requirement;
        public bool DesktopPlay;
        public DateTimeOffset Ends;
        public bool RegionKnown;
        public bool Global;
        public string[] Includes;
        public string[] Excludes;

        public bool MatchesRegion(string region)
        {
            if (!RegionKnown) return false;
            if (region == "") return Global && Excludes.Length == 0;
            return !Excludes.Contains(region) &&
                (Includes.Length == 0 ? Global : Includes.Contains(region));
        }
    }

    internal static class QuestFeed
    {
        public static async Task<List<OrbQuest>> LoadAsync()
        {
            ServicePointManager.SecurityProtocol |= SecurityProtocolType.Tls12;
            var quests = Task.Run(() => Download("quests"));
            var regions = Task.Run(() => Download("regions"));
            await Task.WhenAll(quests, regions).ConfigureAwait(false);
            return Parse(quests.Result, regions.Result, DateTimeOffset.UtcNow);
        }

        private static string Download(string resource)
        {
            var request = (HttpWebRequest)WebRequest.Create("https://api.discordquest.com/api/" + resource);
            request.UserAgent = "Mozilla/5.0";
            request.Accept = "application/json";
            request.AllowAutoRedirect = false;
            request.AutomaticDecompression = DecompressionMethods.GZip | DecompressionMethods.Deflate;
            request.Timeout = 20000;
            request.ReadWriteTimeout = 20000;
            using (var response = request.GetResponse())
            using (var reader = new StreamReader(response.GetResponseStream()))
            {
                return reader.ReadToEnd();
            }
        }

        internal static List<OrbQuest> Parse(string quests, string regions, DateTimeOffset now)
        {
            var serializer = new JavaScriptSerializer { MaxJsonLength = 16 * 1024 * 1024 };
            var entries = serializer.Deserialize<QuestEntry[]>(quests);
            var regionFeed = serializer.Deserialize<RegionFeed>(regions);
            if (entries == null || regionFeed == null || regionFeed.quests == null)
                throw new InvalidDataException("Invalid quest feed.");

            var availability = new Dictionary<string, Territory>(StringComparer.Ordinal);
            foreach (Territory region in regionFeed.quests)
            {
                if (region != null && !string.IsNullOrEmpty(region.id)) availability[region.id] = region;
            }

            var result = new List<OrbQuest>();
            foreach (QuestEntry entry in entries)
            {
                if (entry == null || entry.config == null || string.IsNullOrEmpty(entry.id) || entry.preview == true) continue;
                Territory region;
                availability.TryGetValue(entry.id, out region);
                if (region != null && region.show_age_gate == true) continue;
                QuestConfig config = entry.config;
                DateTimeOffset starts, ends;
                if (!DateTimeOffset.TryParse(config.starts_at, CultureInfo.InvariantCulture, DateTimeStyles.AssumeUniversal, out starts) ||
                    !DateTimeOffset.TryParse(config.expires_at, CultureInfo.InvariantCulture, DateTimeStyles.AssumeUniversal, out ends) ||
                    starts > now || ends <= now) continue;
                Reward[] rewards = config.rewards_config == null ? null : config.rewards_config.rewards;
                int orbs = (rewards ?? new Reward[0]).Where(r => r != null && r.type == 4)
                    .Select(r => r.orb_quantity).DefaultIfEmpty().Max();
                if (orbs <= 0) continue;

                Messages messages = config.messages ?? new Messages();
                string application = config.application == null ? null : config.application.name;
                string game = First(messages.game_title, application, messages.quest_name);
                string title = First(messages.quest_name, game);
                if (title == null) continue;

                object included = region == null ? null : region.regions;
                var regionMap = included as IDictionary<string, object>;
                object excluded = null;
                if (regionMap != null)
                {
                    regionMap.TryGetValue("include", out included);
                    regionMap.TryGetValue("exclude", out excluded);
                }
                string[] includes = RegionCodes(included);
                bool global = region != null && region.is_global == true;
                var tasks = config.task_config_v2 ?? config.task_config;
                var taskItems = tasks == null || tasks.tasks == null
                    ? new Dictionary<string, QuestTask>() : tasks.tasks;
                var requirements = taskItems.Select(task => Requirement(task.Key, task.Value)).Distinct();
                result.Add(new OrbQuest
                {
                    Title = title,
                    Game = game,
                    Application = application,
                    Orbs = orbs,
                    Requirement = taskItems.Count == 0 ? "Условия уточняются" :
                        string.Join(tasks.join_operator == "and" ? " и " : " или ", requirements),
                    DesktopPlay = taskItems.ContainsKey("PLAY_ON_DESKTOP"),
                    Ends = ends,
                    RegionKnown = region != null && region.is_global.HasValue &&
                        (region.regions is IEnumerable) && (global || includes.Length > 0),
                    Global = global,
                    Includes = includes,
                    Excludes = RegionCodes(excluded)
                });
            }
            return result.OrderBy(quest => quest.Ends).ThenBy(quest => quest.Title).ToList();
        }

        private static string First(params string[] values)
        {
            string value = values.FirstOrDefault(text => !string.IsNullOrWhiteSpace(text));
            return value == null ? null : value.Trim();
        }

        private static string[] RegionCodes(object regions)
        {
            var values = regions as IEnumerable;
            return values == null ? new string[0] : values.Cast<object>().OfType<string>()
                .Select(code => code == "UK" ? "GB" : code).ToArray();
        }

        private static string Requirement(string key, QuestTask task)
        {
            string label;
            switch (key)
            {
                case "PLAY_ON_DESKTOP": label = "Играть на ПК"; break;
                case "PLAY_ON_XBOX": label = "Играть на Xbox"; break;
                case "PLAY_ON_PLAYSTATION": label = "Играть на PlayStation"; break;
                case "STREAM_ON_DESKTOP": label = "Стримить на ПК"; break;
                case "WATCH_VIDEO": label = "Смотреть видео"; break;
                case "WATCH_VIDEO_ON_MOBILE": label = "Смотреть на телефоне"; break;
                case "PLAY_ACTIVITY": label = "Играть в активность Discord"; break;
                case "ACHIEVEMENT_IN_ACTIVITY": return "Выполнить задание в активности";
                case "ACHIEVEMENT_IN_GAME": return "Выполнить задание в игре";
                default: return "Особое условие";
            }
            if (task == null || task.target <= 0) return label;
            int minutes = task.target / 60;
            int seconds = task.target % 60;
            string duration = minutes == 0 ? "" : minutes + " мин";
            if (seconds > 0) duration = (duration + " " + seconds + " с").Trim();
            return label + " · " + duration;
        }

        private sealed class QuestEntry
        {
            public string id { get; set; }
            public QuestConfig config { get; set; }
            public bool? preview { get; set; }
        }
        private sealed class QuestConfig
        {
            public string starts_at { get; set; }
            public string expires_at { get; set; }
            public Messages messages { get; set; }
            public QuestApplication application { get; set; }
            public Rewards rewards_config { get; set; }
            public Tasks task_config_v2 { get; set; }
            public Tasks task_config { get; set; }
        }
        private sealed class Messages { public string quest_name { get; set; } public string game_title { get; set; } }
        private sealed class QuestApplication { public string name { get; set; } }
        private sealed class Rewards { public Reward[] rewards { get; set; } }
        private sealed class Reward { public int type { get; set; } public int orb_quantity { get; set; } }
        private sealed class Tasks
        {
            public string join_operator { get; set; }
            public Dictionary<string, QuestTask> tasks { get; set; }
        }
        private sealed class QuestTask { public int target { get; set; } }
        private sealed class RegionFeed { public Territory[] quests { get; set; } }
        private sealed class Territory
        {
            public string id { get; set; }
            public bool? show_age_gate { get; set; }
            public bool? is_global { get; set; }
            public object regions { get; set; }
        }
    }
}
