using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Windows.ApplicationModel.DataTransfer;
using Windows.Storage.Pickers;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private enum View { Library, Specimen, Compare, Glyphs, Collections, Active }
    private readonly Grid studio = new() { RowSpacing = 12 };
    private readonly ContentControl content = new()
    {
        HorizontalContentAlignment = HorizontalAlignment.Stretch,
        VerticalContentAlignment = VerticalAlignment.Stretch
    };
    private readonly TextBlock status = Caption("");
    private readonly Grid library = new() { ColumnSpacing = 16 };
    private readonly StackPanel details = new() { Spacing = 12 };
    private readonly ScrollViewer detailScroll = Scroll();
    private readonly TextBox search = new() { PlaceholderText = "Family, style, maker or file", MaxLength = 128 };
    private readonly ComboBox source = Options("Source", "All faces", "Installed", "Local files", "Favorites", "Active");
    private readonly ComboBox kind = Options("Style", "Any style", "Monospace", "Variable", "Italic", "Bold", "Light");
    private readonly ComboBox script = Options("Script sample", "Any script");
    private readonly ComboBox sort = Options("Sort by", "Family", "Weight", "Glyph count", "File size");
    private readonly ListView choices = new() { SelectionMode = ListViewSelectionMode.Single };
    private readonly Button previous = IconButton("\uE76B", "Previous result page");
    private readonly Button following = IconButton("\uE76C", "Next result page");
    private readonly TextBlock matches = Caption("");
    private readonly ScrollViewer organizerPage = Scroll();
    private readonly ScrollViewer activePage = Scroll();
    private readonly List<(string Key, string Title, string Info)> comparisons = [];
    private readonly Dictionary<string, double[]> variations = [];
    private readonly HashSet<string> loaded = [];
    private Grid? owner;
    private Grid activity = new();
    private Button stop = new();
    private View view;
    private bool busy, polling, redrawPending;
    private JsonElement state, rows, face;
    private string? selected;
    private int resultPage;
    private JsonElement Organizer => state.GetProperty("organizer");
    private JsonElement Groups => Organizer.GetProperty("collections");
    private JsonElement Resources => state.GetProperty("active");
    private JsonElement Samples => Organizer.GetProperty("samples");
    private bool HasFace => selected != null && face.ValueKind == JsonValueKind.Object;
    private bool Compared(string key) => comparisons.Any(f => f.Key == key);
    private bool Favorite(string key) => Organizer.GetProperty("favorites").EnumerateArray().Any(f => f.GetString() == key);
    private static string Text(JsonElement item, string key) => item.GetProperty(key).GetString() ?? "";
    private static TextBlock Paragraph(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap };
    private static ScrollViewer Scroll() => new() { Padding = new(0, 0, 12, 16) };
    private static ComboBox Options(string header, params string[] values) => new()
    {
        Header = header, ItemsSource = values, SelectedIndex = 0, HorizontalAlignment = HorizontalAlignment.Stretch
    };

    private static StackPanel Column(params UIElement[] elements)
    {
        var box = new StackPanel { Spacing = 10 };
        foreach (var item in elements) box.Children.Add(item);
        return box;
    }

    private static StackPanel Strip(params UIElement[] elements)
    {
        var bar = Column(elements);
        bar.Orientation = Orientation.Horizontal;
        bar.Spacing = 8;
        return bar;
    }

    private static Grid Pair(FrameworkElement first, FrameworkElement second)
    {
        var grid = new Grid { ColumnSpacing = 12 };
        grid.ColumnDefinitions.Add(new());
        grid.ColumnDefinitions.Add(new());
        Grid.SetColumn(second, 1);
        grid.Children.Add(first);
        grid.Children.Add(second);
        return grid;
    }

    private Button Navigate(string title, View target) =>
        ActionButton(title, () => { GoTo((int)target); return Task.CompletedTask; });

    private Button CopyButton(string title, string text) => ActionButton(title, () =>
    {
        var package = new DataPackage();
        package.SetText(text);
        Clipboard.SetContent(package);
        Notify("Copied.", InfoBarSeverity.Success);
        return Task.CompletedTask;
    });

    private void BuildPages()
    {
        CanClosePreviewAsync = CloseStudioAsync;
        ReceivePathsAsync = paths =>
        {
            if (busy) throw new InvalidOperationException("Wait for the current task or cancel it before adding fonts.");
            return WorkAsync("Checking local fonts…", () => AddLocalAsync(paths));
        };
        Root.AllowDrop = true;
        Root.DragOver += (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            args.AcceptedOperation = busy ? DataPackageOperation.None : DataPackageOperation.Copy;
            args.Handled = true;
        };
        Root.Drop += async (_, args) =>
        {
            if (!args.DataView.Contains(StandardDataFormats.StorageItems)) return;
            args.Handled = true;
            var deferral = args.GetDeferral();
            try
            {
                await GuardAsync(async () =>
                {
                    var items = await args.DataView.GetStorageItemsAsync();
                    await ReceivePathsAsync(items.Select(i => i.Path).ToArray());
                });
            }
            finally { deferral.Complete(); }
        };
        BindLivePreviews();
        stop = ActionButton("Cancel", async () =>
        {
            if (!polling) return;
            await CallAsync(new { op = "cancel" });
            status.Text = "Stopping…";
        });
        status.VerticalAlignment = VerticalAlignment.Center;
        activity = Row(new ProgressBar { IsIndeterminate = true, Width = 90, VerticalAlignment = VerticalAlignment.Center }, status, stop);
        activity.Visibility = Visibility.Collapsed;
        studio.RowDefinitions.Add(new() { Height = GridLength.Auto });
        studio.RowDefinitions.Add(new());
        Grid.SetRow(content, 1);
        studio.Children.Add(activity);
        studio.Children.Add(content);
        BuildLibrary();
        BuildProofDesk();
        BuildGlyphDesk();

        void Register(View target, string title, string glyph)
        {
            var holder = new Grid();
            var buttons = Strip(ActionButton("Add fonts…", AddFilesAsync, true), ActionButton("Folder…", AddFolderAsync),
                ActionButton("Index installed", IndexInstalledAsync));
            AddPage(title, glyph, holder, () =>
            {
                owner?.Children.Clear();
                owner = holder;
                holder.Children.Add(studio);
                view = target;
                PlaceSampleEditor(target);
                content.Content = target switch
                {
                    View.Library => library, View.Specimen or View.Compare => proofDesk, View.Glyphs => glyphDesk,
                    View.Collections => organizerPage, _ => activePage
                };
                if (!busy) return RefreshAsync();
                redrawPending = true;
                return Task.CompletedTask;
            }, buttons);
        }
        Register(View.Library, "Library", "\uE8F1");
        Register(View.Specimen, "Specimen", "\uE8D2");
        Register(View.Compare, "Compare", "\uE8A9");
        Register(View.Glyphs, "Glyphs", "\uE80A");
        Register(View.Collections, "Collections", "\uE8B7");
        Register(View.Active, "Active fonts", "\uE73E");
        AddAccelerator(VirtualKey.O, VirtualKeyModifiers.Control, async () => await GuardAsync(AddFilesAsync));
        AddAccelerator(VirtualKey.O, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift, async () => await GuardAsync(AddFolderAsync));
        AddAccelerator(VirtualKey.L, VirtualKeyModifiers.Control, () => GoTo((int)View.Library));
        AddAccelerator(VirtualKey.G, VirtualKeyModifiers.Control, () => GoTo((int)View.Glyphs));
        AddAccelerator(VirtualKey.Enter, VirtualKeyModifiers.Control, () => GoTo((int)View.Specimen));
        AddAccelerator(VirtualKey.D, VirtualKeyModifiers.Control, async () => await GuardAsync(FavoriteAsync));
        AddAccelerator(VirtualKey.E, VirtualKeyModifiers.Control, async () => await GuardAsync(CompareSelectedAsync));
        AddAccelerator(VirtualKey.Left, VirtualKeyModifiers.Menu, async () => await GuardAsync(() => StepAsync(-1)));
        AddAccelerator(VirtualKey.Right, VirtualKeyModifiers.Menu, async () => await GuardAsync(() => StepAsync(1)));
        AddAccelerator(VirtualKey.F, VirtualKeyModifiers.Control, () =>
        {
            if (busy) return;
            if (view != View.Glyphs && view != View.Library) GoTo((int)View.Library);
            var box = view == View.Glyphs ? glyphQuery : search;
            DispatcherQueue.TryEnqueue(() => { box.Focus(FocusState.Keyboard); box.SelectAll(); });
        });
    }

    private async Task WorkAsync(string message, Func<Task> work, bool redraw = true)
    {
        if (busy) return;
        busy = true;
        content.IsEnabled = false;
        activity.Visibility = Visibility.Visible;
        stop.Visibility = Visibility.Collapsed;
        status.Text = message;
        try
        {
            if (state.ValueKind == JsonValueKind.Undefined)
            {
                Receive(await CallAsync(new { op = "overview" }));
                int saved = Organizer.GetProperty("remembered").GetArrayLength();
                if (state.GetProperty("reopen").GetBoolean() && saved > 0 && saved <= state.GetProperty("reopenLimit").GetInt32())
                {
                    status.Text = "Reopening remembered local fonts…";
                    await IndexAsync("remembered", [], startup: true);
                }
            }
            await work();
            if (redraw || redrawPending)
            {
                redrawPending = false;
                await DisplayAsync();
            }
        }
        finally
        {
            busy = false;
            polling = false;
            activity.Visibility = Visibility.Collapsed;
            content.IsEnabled = true;
            if (redrawPending)
            {
                redrawPending = false;
                DispatcherQueue.TryEnqueue(async () => await GuardAsync(RefreshAsync));
            }
        }
    }

    private Task RefreshAsync() => WorkAsync("Preparing type library…", () => Task.CompletedTask);

    private async Task<JsonElement> CompleteAsync(object request)
    {
        var result = await CallAsync(request);
        try
        {
            while (result.GetProperty("busy").GetBoolean())
            {
                polling = true;
                stop.Visibility = Visibility.Visible;
                if (result.TryGetProperty("message", out var message)) status.Text = message.GetString() ?? "";
                await Task.Delay(130);
                result = await CallAsync(new { op = "progress" });
            }
            return result;
        }
        finally
        {
            polling = false;
            stop.Visibility = Visibility.Collapsed;
        }
    }

    private void Receive(JsonElement next)
    {
        state = next;
        loaded.Clear();
        foreach (var id in state.GetProperty("loaded").EnumerateArray()) loaded.Add(id.GetString() ?? "");
        comparisons.RemoveAll(f => !loaded.Contains(f.Key));
        foreach (string key in variations.Keys.Where(k => !loaded.Contains(k)).ToArray()) variations.Remove(key);
        if (selected != null && !loaded.Contains(selected)) Select(null);
        int selectedSource = Math.Max(0, source.SelectedIndex);
        string[] names = ["All faces", "Installed", "Local files", "Favorites", "Active",
            .. Groups.EnumerateArray().Select(g => Text(g, "name"))];
        source.ItemsSource = names;
        source.SelectedIndex = selectedSource < names.Length ? selectedSource : 0;
        if (script.Items.Count == 1)
        {
            script.ItemsSource = new[] { "Any script" }.Concat(state.GetProperty("scripts").EnumerateArray().Select(s => s.GetString())).ToArray();
            script.SelectedIndex = 0;
            block.ItemsSource = state.GetProperty("blocks").EnumerateArray().Select(b => b.GetString()).ToArray();
            block.SelectedIndex = 0;
        }
        PopulateSamples();
        if (state.GetProperty("protected").GetString() is string warning)
            Notify($"{warning} Open Collections for recovery.", InfoBarSeverity.Warning);
    }

    private void Select(string? key)
    {
        if (selected == key) return;
        selected = key;
        face = default;
        glyphPage = 0;
        glyphQuery.Text = "";
        block.SelectedIndex = 0;
    }

    private async Task LoadFaceAsync()
    {
        if (selected != null && !HasFace) face = await CallAsync(new { op = "details", key = selected });
    }

    private async Task DisplayAsync()
    {
        var target = view;
        if (target == View.Library) await SearchAsync(selected);
        await LoadFaceAsync();
        if (view != target) return;
        switch (target)
        {
            case View.Library: await DrawDetailsAsync(); break;
            case View.Specimen:
            case View.Compare: await DrawProofDeskAsync(target == View.Compare); break;
            case View.Glyphs: await DrawGlyphsAsync(); break;
            case View.Collections: await DrawCollectionsAsync(); break;
            case View.Active: DrawActive(); break;
        }
    }

    private Task AddFilesAsync() => WorkAsync("Adding local files…", async () =>
    {
        var picker = new FileOpenPicker();
        WinRT.Interop.InitializeWithWindow.Initialize(picker, Hwnd);
        foreach (var ext in new[] { ".ttf", ".otf", ".ttc", ".otc" }) picker.FileTypeFilter.Add(ext);
        var files = await picker.PickMultipleFilesAsync();
        if (files.Count > 0) await AddLocalAsync(files.Select(f => f.Path).ToArray());
    });

    private Task AddFolderAsync() => WorkAsync("Finding local fonts…", async () =>
    {
        if (await OpenFolderAsync() is string folder) await AddLocalAsync([folder]);
    });

    private async Task AddLocalAsync(string[] paths)
    {
        var selection = await CallAsync(new { op = "selection", paths });
        var folders = selection.GetProperty("folders");
        bool recursive = folders.GetArrayLength() > 0;
        if (recursive)
        {
            string preview = string.Join("\n", folders.EnumerateArray().Take(3).Select(f => f.GetString()));
            if (folders.GetArrayLength() > 3) preview += $"\n… and {folders.GetArrayLength() - 3} more";
            if (!await ConfirmAsync($"Index fonts in {folders.GetArrayLength()} local folder(s)?",
                $"{preview}\n\nReads local fonts up to 12 levels deep, at most 60,000 entries and 6,000 faces. Browsing never activates or installs fonts.", "Index folders")) return;
        }
        await IndexAsync("local", paths, recursive);
    }

    private Task IndexInstalledAsync() => WorkAsync("Indexing Windows fonts…", () => IndexAsync("installed", []));

    private async Task IndexAsync(string input, string[] paths, bool folders = false, bool startup = false)
    {
        var result = await CompleteAsync(new { op = "index", source = input, paths, folders });
        if (result.GetProperty("stopped").GetBoolean())
        {
            Notify("Indexing cancelled. Your library and filters are unchanged.");
            return;
        }
        Receive(result.GetProperty("state"));
        face = default;
        if (Text(result, "focus") is { Length: > 0 } key)
        {
            ResetFilters();
            if (input == "local") source.SelectedIndex = 2;
            Select(key);
        }
        if (!startup && view != View.Library) GoTo((int)View.Library);
        int skipped = state.GetProperty("failures").GetInt32();
        Notify($"{result.GetProperty("added")} new faces · {state.GetProperty("copies")} duplicates · {skipped} issues." +
            (skipped > 0 ? " See Collections for details." : ""), skipped > 0 ? InfoBarSeverity.Warning : InfoBarSeverity.Success);
    }

    private void BuildLibrary()
    {
        var panel = new Grid { RowSpacing = 10 };
        panel.RowDefinitions.Add(new() { Height = GridLength.Auto });
        panel.RowDefinitions.Add(new());
        panel.RowDefinitions.Add(new() { Height = GridLength.Auto });
        AutomationProperties.SetName(search, "Search families, styles, makers and file names");
        AutomationProperties.SetName(choices, "Matching typefaces");
        ToolTipService.SetToolTip(script, "Checks representative characters, not a whole language.");
        var reset = IconButton("\uE711", "Clear filters");
        var apply = IconButton("\uE721", "Apply filters");
        search.KeyDown += async (_, e) =>
        {
            if (e.Key != VirtualKey.Enter) return;
            e.Handled = true;
            await GuardAsync(() => ApplyFiltersAsync(false));
        };
        search.TextChanged += (_, _) => ScheduleStudioRefresh(filter: true);
        foreach (var box in new[] { source, kind, script, sort }) box.SelectionChanged += (_, _) => ScheduleStudioRefresh(filter: true);
        apply.Click += async (_, _) => await GuardAsync(() => ApplyFiltersAsync(false));
        reset.Click += async (_, _) => await GuardAsync(() => ApplyFiltersAsync(true));
        var filters = Column(Row(apply, search, reset), Pair(source, kind), Pair(script, sort));
        choices.SelectionChanged += async (_, _) =>
        {
            int index = choices.SelectedIndex;
            if (busy || index < 0 || rows.ValueKind != JsonValueKind.Array) return;
            string key = Text(rows[index], "key");
            if (selected == key) return;
            await GuardAsync(() => WorkAsync("Loading face…", async () =>
            {
                Select(key);
                await LoadFaceAsync();
                await DrawDetailsAsync();
            }, false));
        };
        choices.DoubleTapped += (_, _) => { if (HasFace && !busy) GoTo((int)View.Specimen); };
        previous.Click += async (_, _) => await GuardAsync(() => ResultsPageAsync(-1));
        following.Click += async (_, _) => await GuardAsync(() => ResultsPageAsync(1));
        matches.VerticalAlignment = VerticalAlignment.Center;
        var navigation = Row(previous, matches, following);
        Grid.SetRow(choices, 1);
        Grid.SetRow(navigation, 2);
        panel.Children.Add(filters);
        panel.Children.Add(choices);
        panel.Children.Add(navigation);
        library.ColumnDefinitions.Add(new() { Width = new GridLength(320) });
        library.ColumnDefinitions.Add(new());
        detailScroll.Content = Column(libraryEditor, details);
        Grid.SetColumn(detailScroll, 1);
        library.Children.Add(panel);
        library.Children.Add(detailScroll);
    }

    private void ResetFilters()
    {
        search.Text = "";
        source.SelectedIndex = kind.SelectedIndex = script.SelectedIndex = sort.SelectedIndex = 0;
        resultPage = 0;
    }

    private Task ApplyFiltersAsync(bool reset) => WorkAsync("Filtering faces…", () =>
    {
        if (reset) ResetFilters();
        resultPage = 0;
        Select(null);
        return Task.CompletedTask;
    });

    private Task ResultsPageAsync(int step) => WorkAsync("Loading results…", () =>
    {
        resultPage = Math.Max(0, resultPage + step);
        Select(null);
        return Task.CompletedTask;
    });

    private async Task SearchAsync(string? focus)
    {
        var result = await CallAsync(new
        {
            op = "find", query = search.Text, source = source.SelectedIndex, style = kind.SelectedIndex,
            script = script.SelectedIndex, sort = sort.SelectedIndex, page = resultPage, focus
        });
        rows = result.GetProperty("items");
        resultPage = result.GetProperty("page").GetInt32();
        int pages = result.GetProperty("pages").GetInt32();
        matches.Text = $"{result.GetProperty("count")} of {loaded.Count} faces" + (pages > 1 ? $"  ·  {resultPage + 1} / {pages}" : "");
        previous.IsEnabled = resultPage > 0;
        following.IsEnabled = resultPage + 1 < pages;
        ResetCardQueue();
        choices.Items.Clear();
        foreach (var item in rows.EnumerateArray())
            choices.Items.Add(FaceCard(item));
        int index = rows.GetArrayLength() == 0 ? -1 : result.GetProperty("index").GetInt32();
        choices.SelectedIndex = index;
        Select(index < 0 ? null : Text(rows[index], "key"));
        if (choices.SelectedItem != null) choices.ScrollIntoView(choices.SelectedItem);
    }

    private Task StepAsync(int direction) => WorkAsync("Moving through matching faces…", async () =>
    {
        if (view is not (View.Library or View.Specimen or View.Glyphs)) return;
        if (choices.SelectedIndex < 0 || Text(rows[choices.SelectedIndex], "key") != selected) await SearchAsync(selected);
        int next = choices.SelectedIndex + direction;
        if (next < 0 && previous.IsEnabled || next >= choices.Items.Count && following.IsEnabled)
        {
            resultPage += direction;
            await SearchAsync(null);
            next = direction < 0 ? choices.Items.Count - 1 : 0;
        }
        if (next < 0 || next >= choices.Items.Count) return;
        choices.SelectedIndex = next;
        Select(Text(rows[next], "key"));
    });

    private StackPanel EmptyFace()
    {
        var empty = Column(new FontIcon { Glyph = "\uE8D2", FontSize = 54 }, Heading(loaded.Count == 0 ? "Start a type library" : "Choose a face"),
            Paragraph(loaded.Count == 0
                ? "Drop local TTF, OTF, TTC or OTC files or folders, or index installed Windows fonts. Previews use actual outlines without registering the files."
                : "Select a matching typeface in Library or clear the current filters."));
        if (view != View.Library) empty.Children.Add(Navigate("Open library", View.Library));
        else if (loaded.Count == 0) empty.Children.Add(ActionButton("Add fonts…", AddFilesAsync, true));
        else empty.Children.Add(ActionButton("Clear filters", () => ApplyFiltersAsync(true)));
        if (Organizer.GetProperty("remembered").GetArrayLength() > 0)
            empty.Children.Add(ActionButton("Reopen saved paths", ReopenAsync));
        return empty;
    }

    private async Task DrawDetailsAsync()
    {
        details.Children.Clear();
        detailScroll.ChangeView(null, 0, null);
        libraryEditor.Visibility = ShowIf(loaded.Count > 0);
        if (!HasFace || selected == null)
        {
            details.Children.Add(Card(EmptyFace()));
            return;
        }
        var title = Heading(Text(face, "title"));
        title.TextWrapping = TextWrapping.Wrap;
        details.Children.Add(title);
        details.Children.Add(Strip(Navigate("Specimen", View.Specimen), Navigate("Glyphs", View.Glyphs), Navigate($"Compare ({comparisons.Count})", View.Compare)));
        details.Children.Add(SelectionButtons());
        details.Children.Add(await SwatchAsync(selected, Text(face, "title"), SampleSize, 3, PreviewWidth(390)));
        details.Children.Add(Metadata());
    }

    private StackPanel SelectionButtons() => Strip(
        ActionButton(selected != null && Favorite(selected) ? "★ Favorited" : "☆ Favorite", FavoriteAsync),
        ActionButton(selected != null && Compared(selected) ? "Compared" : "Compare +", CompareSelectedAsync),
        CollectMenu());

    private Task FavoriteAsync()
    {
        if (selected == null) throw new InvalidOperationException("Select a typeface first.");
        return OrganizeAsync(new { kind = "favorite", key = selected });
    }

    private Task CompareSelectedAsync()
    {
        if (selected == null || !HasFace) throw new InvalidOperationException("Select a typeface first.");
        return ToggleComparisonAsync(face);
    }

    private Task ToggleComparisonAsync(JsonElement item) => WorkAsync("Updating comparison…", () =>
    {
        string key = Text(item, "key");
        if (Compared(key)) comparisons.RemoveAll(f => f.Key == key);
        else
        {
            if (comparisons.Count >= 8) throw new InvalidOperationException("Compare up to eight faces. Remove one first.");
            comparisons.Add((key, Text(item, "title"), $"{Text(item, "source")} · {item.GetProperty("weight")} · {item.GetProperty("glyphs")} glyphs"));
        }
        return Task.CompletedTask;
    });
}
