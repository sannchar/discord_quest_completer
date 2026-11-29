using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Text.RegularExpressions;
using System.Threading;
using System.Web.Script.Serialization;

namespace DiscordQuest
{
    internal sealed class GameCatalog
    {
        private const string CatalogUrl = "https://discord.com/api/v9/applications/detectable";
        private static readonly char[] InvalidFileNameChars = Path.GetInvalidFileNameChars();
        private static readonly Regex DeviceName = new Regex(
            @"^(CON|PRN|AUX|NUL|COM[0-9¹²³]|LPT[0-9¹²³])(?:\.|$)",
            RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
        private readonly string cachePath;

        public GameCatalog(string cachePath)
        {
            this.cachePath = cachePath;
        }

        public List<Preset> Read()
        {
            return ReadEntries().Values.Select(entry => entry.Preset).ToList();
        }

        public List<Preset> Refresh(HashSet<string> knownTitles)
        {
            List<Entry> downloaded = Download();
            using (var mutex = new Mutex(false, @"Local\DiscordQuestRunner.GameCatalog"))
            {
                try
                {
                    if (!mutex.WaitOne(TimeSpan.FromSeconds(5)))
                    {
                        throw new IOException("The catalog is being updated.");
                    }
                }
                catch (AbandonedMutexException)
                {
                    // The previous owner exited before releasing the lock.
                }

                try
                {
                    Dictionary<string, Entry> saved = ReadEntries();
                    int previousCount = saved.Count;
                    foreach (Entry entry in downloaded)
                    {
                        string title = entry.Preset.Title;
                        if (!knownTitles.Contains(title) && !saved.ContainsKey(title))
                        {
                            saved.Add(title, entry);
                        }
                    }
                    if (saved.Count != previousCount)
                    {
                        Save(saved.Values);
                    }
                    return saved.Values.Select(entry => entry.Preset).ToList();
                }
                finally
                {
                    mutex.ReleaseMutex();
                }
            }
        }

        private Dictionary<string, Entry> ReadEntries()
        {
            var saved = new Dictionary<string, Entry>(StringComparer.Ordinal);
            try
            {
                using (var file = new FileStream(cachePath, FileMode.Open, FileAccess.Read,
                    FileShare.Read | FileShare.Delete))
                using (var reader = new StreamReader(file))
                {
                    string line;
                    while ((line = reader.ReadLine()) != null)
                    {
                        int separator = line.LastIndexOf('|');
                        if (separator < 1) continue;
                        Entry entry = CreateEntry(line.Substring(0, separator), line.Substring(separator + 1));
                        if (entry != null) saved[entry.Preset.Title] = entry;
                    }
                }
            }
            catch (FileNotFoundException) { }
            catch (DirectoryNotFoundException) { }
            return saved;
        }

        private void Save(IEnumerable<Entry> entries)
        {
            Directory.CreateDirectory(Path.GetDirectoryName(cachePath));
            string temporaryPath = cachePath + ".tmp";
            try
            {
                File.WriteAllLines(temporaryPath, entries.Select(entry => entry.Serialized));
                if (File.Exists(cachePath))
                {
                    File.Replace(temporaryPath, cachePath, null);
                }
                else
                {
                    File.Move(temporaryPath, cachePath);
                }
            }
            finally
            {
                if (File.Exists(temporaryPath)) File.Delete(temporaryPath);
            }
        }

        private static List<Entry> Download()
        {
            ServicePointManager.SecurityProtocol |= SecurityProtocolType.Tls12;
            var request = (HttpWebRequest)WebRequest.Create(CatalogUrl);
            request.UserAgent = "DiscordQuestRunner";
            request.AllowAutoRedirect = false;
            request.Timeout = 20000;
            request.ReadWriteTimeout = 20000;
            var serializer = new JavaScriptSerializer { MaxJsonLength = 16 * 1024 * 1024 };
            CatalogGame[] games;
            using (var response = (HttpWebResponse)request.GetResponse())
            using (var reader = new StreamReader(response.GetResponseStream()))
            {
                games = serializer.Deserialize<CatalogGame[]>(reader.ReadToEnd());
            }
            if (games == null || games.Length == 0)
            {
                throw new InvalidDataException("The Discord catalog is empty.");
            }

            var entries = new List<Entry>();
            foreach (CatalogGame game in games)
            {
                if (game == null || game.executables == null) continue;
                foreach (CatalogExecutable executable in game.executables)
                {
                    if (executable == null || executable.os != "win32") continue;
                    Entry entry = CreateEntry(game.name, executable.name);
                    if (entry == null) continue;
                    entries.Add(entry);
                    break;
                }
            }
            return entries;
        }

        private static Entry CreateEntry(string title, string path)
        {
            if (string.IsNullOrWhiteSpace(title) || string.IsNullOrWhiteSpace(path)) return null;
            title = title.Trim();
            if (title.Any(char.IsControl)) return null;

            string relativePath = path.Trim().TrimStart('>').Replace('/', '\\');
            string[] segments = relativePath.Split('\\');
            if (!relativePath.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) ||
                segments.Any(segment => segment.Length == 0 || segment.EndsWith(".") ||
                    segment.EndsWith(" ") || segment.IndexOfAny(InvalidFileNameChars) >= 0 ||
                    DeviceName.IsMatch(segment)))
            {
                return null;
            }

            string folder = string.Join("_", title.Split(InvalidFileNameChars)).TrimEnd(' ', '.');
            if (folder.Length == 0 || DeviceName.IsMatch(folder)) folder = "_" + folder;
            string directory = Path.Combine("fake_games", folder, Path.GetDirectoryName(relativePath));
            return new Entry
            {
                Preset = new Preset(title, segments[segments.Length - 1], directory),
                Serialized = title + "|" + relativePath
            };
        }

        private sealed class Entry
        {
            public Preset Preset;
            public string Serialized;
        }

        private sealed class CatalogGame
        {
            public string name { get; set; }
            public CatalogExecutable[] executables { get; set; }
        }

        private sealed class CatalogExecutable
        {
            public string os { get; set; }
            public string name { get; set; }
        }
    }
}
