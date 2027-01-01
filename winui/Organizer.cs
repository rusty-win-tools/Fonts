using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private int selectedCollection, memberPage;
    private string collectionName = "";

    private Task OrganizeAsync(object change) => WorkAsync("Saving organizer…", async () =>
    {
        Receive(await CallAsync(new { op = "organize", change }));
        Notify("Saved in the local Fonts profile.", InfoBarSeverity.Success);
    });

    private Task ReopenAsync() => WorkAsync("Reopening selected paths…", () => IndexAsync("remembered", []));

    private DropDownButton CollectMenu()
    {
        var menu = new MenuFlyout();
        var manage = new MenuFlyoutItem { Text = "Manage collections" };
        manage.Click += (_, _) => GoTo((int)View.Collections);
        menu.Items.Add(manage);
        if (selected is string key)
        {
            for (int i = 0; i < Groups.GetArrayLength(); i++)
            {
                int index = i;
                bool member = Groups[i].GetProperty("members").EnumerateArray().Any(m => m.GetString() == key);
                var action = new ToggleMenuFlyoutItem { Text = Text(Groups[i], "name"), IsChecked = member };
                action.Click += async (_, _) => await GuardAsync(() => OrganizeAsync(new
                {
                    kind = "membership", index, keys = new[] { key }, remove = member
                }));
                menu.Items.Add(action);
            }
        }
        return new DropDownButton { Content = "Collect", Flyout = menu };
    }

    private async Task RememberAsync(string key, string path)
    {
        bool startup = state.GetProperty("reopen").GetBoolean();
        if (!await ConfirmAsync("Remember this font path?",
            $"{path}\n\nThis stores the local path in the Fonts profile. " +
            (startup ? "Fonts will read this file at launch." : "Reopen it from Collections, or enable reopening at launch there.") +
            " It will never activate automatically.", "Remember")) return;
        await OrganizeAsync(new { kind = "remember", key });
    }

    private Task SetStartupAsync(bool enabled) => WorkAsync("Updating startup preference…", async () =>
    {
        if (enabled && !await ConfirmAsync("Reopen remembered files at launch?",
            $"At each launch, read only your remembered font files (up to {state.GetProperty("reopenLimit")}). This does not index folders, activate or install fonts.",
            "Enable")) return;
        Receive(await CallAsync(new { op = "reopen_at_launch", enabled }));
    });

    private async Task DrawCollectionsAsync()
    {
        var panel = Column();
        if (state.GetProperty("protected").GetString() is string warning)
            panel.Children.Add(Card(Column(Heading("Read-only organizer"), Paragraph(warning),
                ActionButton("Preserve file and reset…", ArchiveAsync))));
        var name = new TextBox { Header = "New name", Text = collectionName, MaxLength = 48, PlaceholderText = "Project or purpose" };
        AutomationProperties.SetName(name, "Name for a new or renamed collection");
        name.TextChanged += (_, _) => collectionName = name.Text;
        var group = new ComboBox
        {
            Header = "Collection", ItemsSource = Groups.EnumerateArray().Select(g => Text(g, "name")).ToArray(),
            PlaceholderText = "No collections", MinWidth = 0, HorizontalAlignment = HorizontalAlignment.Stretch
        };
        var membership = new StackPanel { Spacing = 10 };
        async Task UpdateGroupAsync()
        {
            membership.Children.Clear();
            int index = group.SelectedIndex;
            if (index < 0)
            {
                membership.Children.Add(Hint("Enter a name and choose Create. Use Collect on a face to add it to your collection."));
                return;
            }
            selectedCollection = index;
            var entries = Groups[index].GetProperty("members");
            int connected = entries.EnumerateArray().Count(e => loaded.Contains(e.GetString() ?? ""));
            var actions = RustyUi.Toolbar(ActionButton("Browse", () => ShowCollectionAsync(index)), ActionButton("Rename", () => NameAsync(index, name.Text)),
                ActionButton("Delete…", () => DeleteCollectionAsync(index)));
            membership.Children.Add(WithActions(Hint($"{connected} of {entries.GetArrayLength()} members indexed"), actions, 460));
            if (HasFace && selected is string key)
            {
                bool member = entries.EnumerateArray().Any(e => e.GetString() == key);
                var change = ActionButton(member ? "Remove selected face" : "Add selected face",
                    () => OrganizeAsync(new { kind = "membership", index, keys = new[] { key }, remove = member }));
                membership.Children.Add(RustyUi.Inset(WithActions(Paragraph($"Selected: {Text(face, "title")}"), change, 410)));
            }
            if (comparisons.Count > 0)
                membership.Children.Add(ActionButton($"Add comparison ({comparisons.Count})", () => OrganizeAsync(new
                {
                    kind = "membership", index, keys = comparisons.Select(c => c.Key).ToArray(), remove = false
                })));
            if (connected == 0)
            {
                membership.Children.Add(Hint(entries.GetArrayLength() == 0
                    ? "This collection has no members yet. Choose Collect in Library to add faces."
                    : "Add the files again or index installed fonts to reconnect these members."));
                return;
            }
            var result = await CallAsync(new { op = "find", query = "", source = index + 5,
                style = 0, script = 0, sort = 0, page = memberPage });
            memberPage = result.GetProperty("page").GetInt32();
            var members = new ListView { MaxHeight = 292, IsItemClickEnabled = true, ItemContainerStyle = StyleFor("ResultItem") };
            AutomationProperties.SetName(members, "Open a collection member in Specimen");
            static Grid MemberRow(string title, string source, string glyphs, bool header = false) =>
                RustyUi.Cells((RustyUi.Cell(title, muted: header), 2.4),
                    (RustyUi.Cell(source, muted: true), 1.15), (RustyUi.Cell(glyphs, numeric: true, muted: header), 1));
            var labels = MemberRow("Face", "Source", "Glyphs", true);
            labels.Margin = new Thickness(12, 4, 14, 0);
            membership.Children.Add(labels);
            foreach (var item in result.GetProperty("items").EnumerateArray())
            {
                var entry = MemberRow(Text(item, "title"), Text(item, "source"), $"{item.GetProperty("glyphs").GetInt32():N0}");
                entry.Tag = Text(item, "key");
                AutomationProperties.SetName(entry, $"{Text(item, "title")}, {Text(item, "source")}, {item.GetProperty("glyphs")} glyphs");
                members.Items.Add(entry);
                if (Text(item, "key") == selected) members.SelectedItem = entry;
            }
            members.ItemClick += (_, args) =>
            {
                if (args.ClickedItem is FrameworkElement { Tag: string key }) OpenFace(key, View.Specimen);
            };
            membership.Children.Add(members);
            int count = result.GetProperty("pages").GetInt32();
            if (count <= 1) return;
            var earlier = IconButton("\uE76B", "Previous member page");
            var later = IconButton("\uE76C", "Next member page");
            earlier.IsEnabled = memberPage > 0;
            later.IsEnabled = memberPage + 1 < count;
            earlier.Click += async (_, _) => { memberPage--; await GuardAsync(RefreshAsync); };
            later.Click += async (_, _) => { memberPage++; await GuardAsync(RefreshAsync); };
            var page = RustyUi.Cell($"Page {memberPage + 1} of {count}", muted: true);
            page.TextAlignment = TextAlignment.Center;
            membership.Children.Add(Row(earlier, page, later));
        }
        group.SelectedIndex = Math.Min(selectedCollection, Groups.GetArrayLength() - 1);
        group.SelectionChanged += async (_, _) =>
        {
            if (busy || group.SelectedIndex < 0) return;
            selectedCollection = group.SelectedIndex;
            memberPage = 0;
            await GuardAsync(RefreshAsync);
        };
        await UpdateGroupAsync();
        var favorites = ActionButton($"Browse favorites ({Organizer.GetProperty("favorites").GetArrayLength()})", () => ShowCollectionAsync(null));
        var create = ActionButton("Create", () => NameAsync(null, name.Text), true);
        create.VerticalAlignment = VerticalAlignment.Bottom;
        var organizer = Card(Column(WithActions(Heading("Manage faces"), favorites, 360),
            Hint("Membership follows file contents and face index, even when you move a font."),
            RustyUi.Pair(group, WithActions(name, create, 216), 425, .8), membership));
        organizer.VerticalAlignment = VerticalAlignment.Top;
        var files = new ListView { MaxHeight = 210, SelectionMode = ListViewSelectionMode.Single, ItemContainerStyle = StyleFor("ResultItem") };
        AutomationProperties.SetName(files, "Remembered local font paths");
        files.ItemsSource = Organizer.GetProperty("remembered").EnumerateArray().Select(p => p.GetString()).ToArray();
        var paths = Column(Heading($"Remembered paths ({files.Items.Count})"),
            Hint("Paths are saved in plain text only when requested. Index installed refreshes Windows fonts and these files. Activation is never restored."));
        bool startup = state.GetProperty("reopen").GetBoolean();
        if (startup || files.Items.Count > 0)
            paths.Children.Add(ActionButton(startup ? "Stop reopening at launch" : "Reopen at launch…",
                () => SetStartupAsync(!startup)));
        if (files.Items.Count == 0) paths.Children.Add(Hint("Choose Remember file path on a local face to reopen it here."));
        else
        {
            paths.Children.Add(files);
            var selectedPath = Hint("");
            selectedPath.Visibility = Visibility.Collapsed;
            selectedPath.IsTextSelectionEnabled = true;
            paths.Children.Add(selectedPath);
            var forget = ActionButton("Forget path", () =>
            {
                if (files.SelectedItem is not string path) throw new InvalidOperationException("Choose a path first.");
                return OrganizeAsync(new { kind = "forget", path });
            });
            forget.IsEnabled = false;
            files.SelectionChanged += (_, _) =>
            {
                selectedPath.Text = files.SelectedItem as string ?? "";
                selectedPath.Visibility = ShowIf(files.SelectedItem is string);
                forget.IsEnabled = files.SelectedItem is string;
            };
            paths.Children.Add(RustyUi.Toolbar(ActionButton("Reopen saved paths", ReopenAsync), forget));
        }
        var saved = Column(Heading($"Saved specimens ({Samples.GetArrayLength()})"),
            Hint(Samples.GetArrayLength() == 0 ? "Use Save text in Library, Specimen or Compare to reuse custom samples."
                : "Choose a saved sample in Library, Specimen or Compare."));
        foreach (var (text, index) in Samples.EnumerateArray().Select((s, i) => (s.GetString() ?? "", i)))
        {
            var excerpt = Paragraph(text);
            excerpt.MaxLines = 3;
            excerpt.TextTrimming = TextTrimming.CharacterEllipsis;
            saved.Children.Add(Row(new FontIcon { Glyph = "\uE8D2" }, excerpt, ActionButton("Remove…", async () =>
            {
                if (await ConfirmAsync("Remove saved specimen?", "This removes the saved text from the local Fonts profile.", "Remove"))
                    await OrganizeAsync(new { kind = "remove_sample", index });
            })));
        }
        panel.Children.Add(RustyUi.Pair(organizer, Column(Card(paths), Card(saved)), 837, 1.35));
        if (state.GetProperty("failures").GetInt32() > 0)
        {
            var issues = string.Join("\n\n", state.GetProperty("issues").EnumerateArray().Select(i => i.GetString()));
            panel.Children.Add(Card(Column(Heading($"Indexing issues ({state.GetProperty("failures")})"), Paragraph(issues))));
        }
        organizerPage.Content = panel;
    }

    private Task ShowCollectionAsync(int? index)
    {
        ResetFilters();
        source.SelectedIndex = index is int group ? group + 5 : 3;
        Select(null);
        GoTo((int)View.Library);
        return Task.CompletedTask;
    }

    private Task NameAsync(int? index, string name) => WorkAsync("Saving collection…", async () =>
    {
        Receive(await CallAsync(new { op = "organize", change = new { kind = "name", index, name } }));
        collectionName = "";
        selectedCollection = index ?? Groups.GetArrayLength() - 1;
        memberPage = 0;
    });

    private async Task DeleteCollectionAsync(int index)
    {
        if (!await ConfirmAsync("Delete collection?",
            $"Remove “{Text(Groups[index], "name")}” and its memberships? No font files will be deleted.", "Delete")) return;
        if (source.SelectedIndex >= 5) source.SelectedIndex = 0;
        await OrganizeAsync(new { kind = "delete", index });
    }

    private Task ArchiveAsync() => WorkAsync("Preserving the unreadable organizer…", async () =>
    {
        if (!await ConfirmAsync("Back up and reset this organizer?",
            "Preserve the unreadable library alongside the original, then start a new empty organizer. This never changes your font files.", "Back up and reset")) return;
        var result = await CallAsync(new { op = "archive" });
        Receive(result.GetProperty("state"));
        Notify($"Original saved as {Text(result, "backup")}.", InfoBarSeverity.Success);
    });

    private Task UnloadAsync(string key, string path) => WorkAsync("Removing file from library…", async () =>
    {
        if (!await ConfirmAsync("Remove local file?",
            $"{path}\n\nRemove its faces and forget the path. Your file, favorites and collection memberships will remain intact.", "Remove")) return;
        Receive(await CallAsync(new { op = "unload", key }));
        if (view != View.Library) GoTo((int)View.Library);
    });

    private void DrawActive()
    {
        int count = Resources.GetArrayLength();
        var tools = RustyUi.Toolbar(ActionButton("Browse local files", () =>
        {
            ResetFilters();
            source.SelectedIndex = 2;
            GoTo((int)View.Library);
            return Task.CompletedTask;
        }));
        if (count > 0) tools.Children.Add(ActionButton("Deactivate all…", () => ResourceAsync("release", null)));
        var panel = Column(WithActions(Heading(count == 1 ? "1 active file" : $"{count} active files"), tools),
            Hint("Only files activated by this window are listed. Reopen other apps to refresh their fonts. Close dependent documents before deactivating."));
        if (selected is string current && HasFace && !face.GetProperty("installed").GetBoolean() && OwnedResource(current) == null)
            panel.Children.Add(RustyUi.Inset(WithActions(Paragraph($"Selected: {Text(face, "title")}"),
                ActionButton("Activate selected…", () => ResourceAsync("activate", current)), 425)));
        if (count == 0)
        {
            panel.Children.Add(RustyUi.Empty("\uE8D2", "Browsing does not activate fonts",
                "Verify the source and license of a trusted local font. Choose Activate temporarily on its face details to use it in other Windows apps."));
            panel.Children.Add(Navigate("Browse library", View.Library));
        }
        else
        {
            var entries = Column();
            foreach (var active in Resources.EnumerateArray())
            {
                string key = Text(active, "key");
                var inspect = ActionButton("Inspect", () => { OpenFace(key, View.Specimen); return Task.CompletedTask; });
                inspect.IsEnabled = loaded.Contains(key);
                var path = Hint(Text(active, "path"));
                path.IsTextSelectionEnabled = true;
                var identity = Column(FaceTitle(Text(active, "title")), path);
                identity.Spacing = 3;
                var resources = RustyUi.Cell($"{active.GetProperty("count")} resources", numeric: true);
                var data = RustyUi.Cells((identity, 3), (resources, 1));
                var actions = RustyUi.Toolbar(inspect, ActionButton("Deactivate…", () => ResourceAsync("deactivate", key)));
                actions.VerticalAlignment = VerticalAlignment.Center;
                entries.Children.Add(WithActions(data, actions, 645));
            }
            panel.Children.Add(Card(entries));
        }
        activePage.Content = panel;
    }

    private string? OwnedResource(string key)
    {
        string file = key.Split(':')[0] + ":";
        return Resources.EnumerateArray().Select(a => Text(a, "key")).FirstOrDefault(k => k.StartsWith(file, StringComparison.Ordinal));
    }

    private Task ResourceAsync(string action, string? key) => WorkAsync("Reviewing Windows font resources…", async () =>
    {
        await ConfirmResourceAsync(action, key);
    });

    private async Task<bool?> ConfirmResourceAsync(string action, string? key)
    {
        var prompt = await CallAsync(new { op = "prepare", action, key });
        if (!await ConfirmAsync(Text(prompt, "title"), Text(prompt, "details"), Text(prompt, "accept")))
        {
            await CallAsync(new { op = "decline" });
            return null;
        }
        status.Text = "Updating session resources…";
        var result = await CallAsync(new { op = "confirm", prompt = prompt.GetProperty("prompt").GetUInt64() });
        Receive(result.GetProperty("state"));
        bool ok = result.GetProperty("ok").GetBoolean();
        Notify(Text(result, "message"), ok ? InfoBarSeverity.Success : InfoBarSeverity.Warning);
        return ok;
    }

    private async Task<bool> CloseStudioAsync()
    {
        if (busy)
        {
            Notify("Wait for the current operation or cancel indexing first.");
            return false;
        }
        if (state.ValueKind != JsonValueKind.Object) return true;
        if ((CustomSample || collectionName.Length > 0) && !await ConfirmAsync("Discard unsaved text?",
            "A specimen or collection name is still a draft. Save it first to keep it.", "Discard")) return false;
        if (Resources.GetArrayLength() == 0) return true;
        bool? released = null;
        string warning = "Windows could not release every font.";
        try
        {
            await WorkAsync("Releasing session fonts…", async () =>
            {
                released = await ConfirmResourceAsync("release", null);
            }, false);
            if (released == null) return false;
            if (Resources.GetArrayLength() == 0) return true;
            if (view == View.Active) DrawActive();
        }
        catch (PreviewException error)
        {
            warning = error.Message;
        }
        return await ConfirmAsync("Font cleanup incomplete",
            $"{warning}\n\nCancel to close dependent applications and retry. If you close anyway, some temporary fonts may remain available until you sign out of Windows.",
            "Close anyway");
    }
}
