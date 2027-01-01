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
    private readonly Grid studio = new();
    private readonly ContentControl content = new()
    {
        HorizontalContentAlignment = HorizontalAlignment.Stretch,
        VerticalContentAlignment = VerticalAlignment.Stretch
    };
    private readonly TextBlock status = Caption("");
    private const double LibrarySplit = 688;
    private double SurfaceWidth => PageSurface.ActualWidth > 0 ? PageSurface.ActualWidth : 900;
    private static double ListWidth(double width) => Math.Clamp((width - 12) * .39, 294, 440);
    private int LibraryProofWidth() => PreviewWidth(SurfaceWidth - 36 - (SurfaceWidth < LibrarySplit ? 0 : ListWidth(SurfaceWidth) + 12));
    private readonly Grid library = new() { RowSpacing = 12 };
    private Grid resultsArea = new();
    private readonly ScrollViewer libraryStart = new()
    {
        HorizontalContentAlignment = HorizontalAlignment.Center, VerticalContentAlignment = VerticalAlignment.Center
    };
    private readonly StackPanel details = new() { Spacing = 12 };
    private readonly ScrollViewer detailScroll = Scroll();
    private readonly TextBox search = new() { PlaceholderText = "Family, style, maker or file", MaxLength = 128 };
    private readonly ComboBox source = Options("Source", "All faces", "Installed", "Local files", "Favorites", "Active");
    private readonly ComboBox kind = Options("Style", "Any style", "Monospace", "Variable", "Italic", "Bold", "Light");
    private readonly ComboBox script = Options("Script sample", "Any script");
    private readonly ComboBox sort = Options("Sort by", "Family", "Weight", "Glyph count", "File size");
    private readonly ListView choices = new() { SelectionMode = ListViewSelectionMode.Single, ItemContainerStyle = StyleFor("ResultItem") };
    private readonly Button previous = IconButton("\uE76B", "Previous result page");
    private readonly Button following = IconButton("\uE76C", "Next result page");
    private readonly TextBlock matches = RustyUi.Cell("", muted: true);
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
    private static ScrollViewer Scroll() => new() { Padding = new(0, 0, 12, 12), HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private static TextBlock Hint(string text)
    {
        var hint = Caption(text);
        hint.TextWrapping = TextWrapping.Wrap;
        hint.TextTrimming = TextTrimming.None;
        return hint;
    }

    private static TextBlock FaceTitle(string title)
    {
        var label = Heading(title);
        label.TextWrapping = TextWrapping.Wrap;
        label.TextTrimming = TextTrimming.None;
        return label;
    }

    private static Grid Datum(string label, string value, bool numeric = false) =>
        RustyUi.Cells((Hint(label), 1), (numeric ? RustyUi.Cell(value, numeric: true) : Paragraph(value), numeric ? .7 : 2));

    private static ComboBox Options(string header, params string[] values) => new()
    {
        Header = header, ItemsSource = values, SelectedIndex = 0, MinWidth = 0, HorizontalAlignment = HorizontalAlignment.Stretch
    };

    private static StackPanel Column(params UIElement[] elements)
    {
        var box = new StackPanel { Spacing = 10 };
        foreach (var item in elements) box.Children.Add(item);
        return box;
    }

    private static Grid WithActions(FrameworkElement label, FrameworkElement actions, double breakpoint = 515)
    {
        var grid = RustyUi.Pair(label, actions, breakpoint);
        grid.SizeChanged += (_, args) =>
        {
            bool stacked = args.NewSize.Width < breakpoint;
            grid.ColumnDefinitions[1].Width = stacked ? new GridLength(1, GridUnitType.Star) : GridLength.Auto;
            actions.HorizontalAlignment = stacked ? HorizontalAlignment.Left : HorizontalAlignment.Right;
            if (actions is Panel) actions.MaxWidth = args.NewSize.Width * (stacked ? 1 : .68);
        };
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
        activity.Margin = new Thickness(0, 0, 0, 10);
        studio.RowDefinitions.Add(new() { Height = GridLength.Auto });
        studio.RowDefinitions.Add(new());
        Grid.SetRow(content, 1);
        studio.Children.Add(activity);
        studio.Children.Add(content);
        BuildLibrary();
        BuildProofDesk();
        BuildGlyphDesk();

        var files = ActionButton("Add fonts…", AddFilesAsync, true);
        var folder = ActionButton("Folder…", AddFolderAsync);
        ToolTipService.SetToolTip(files, "Add local font files (Ctrl+O)");
        ToolTipService.SetToolTip(folder, "Index a local folder (Ctrl+Shift+O)");
        var buttons = RustyUi.Toolbar(files, folder, ActionButton("Index installed", IndexInstalledAsync));
        void Register(View target, string title, string glyph)
        {
            var holder = new Grid();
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
        var panel = new Grid { RowSpacing = 8 };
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
        var query = Row(apply, search, reset);
        query.VerticalAlignment = VerticalAlignment.Bottom;
        var filters = RustyUi.Pair(RustyUi.Pair(source, kind, 264), RustyUi.Pair(script, sort, 264), 540);
        var tools = Scroll();
        tools.Padding = new Thickness(0);
        tools.Content = RustyUi.Inset(RustyUi.Pair(query, filters, 840, .46));
        library.SizeChanged += (_, args) => tools.MaxHeight = args.NewSize.Height * .42;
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
        matches.TextAlignment = TextAlignment.Center;
        var navigation = Row(previous, matches, following);
        Grid.SetRow(navigation, 1);
        panel.Children.Add(choices);
        panel.Children.Add(navigation);
        var results = Card(panel);
        results.Padding = new Thickness(6);
        detailScroll.Content = Column(libraryEditor, details);
        resultsArea = RustyUi.Pair(results, detailScroll, LibrarySplit);
        resultsArea.RowDefinitions[0].Height = new GridLength(1, GridUnitType.Star);
        resultsArea.RowDefinitions[1].Height = new GridLength(0);
        resultsArea.SizeChanged += (_, args) =>
        {
            bool stacked = args.NewSize.Width < LibrarySplit;
            resultsArea.ColumnDefinitions[0].Width = stacked ? new GridLength(1, GridUnitType.Star) : new GridLength(ListWidth(args.NewSize.Width));
            resultsArea.RowDefinitions[1].Height = stacked ? new GridLength(1.25, GridUnitType.Star) : new GridLength(0);
        };
        library.RowDefinitions.Add(new() { Height = GridLength.Auto });
        library.RowDefinitions.Add(new());
        Grid.SetRow(resultsArea, 1);
        Grid.SetRow(libraryStart, 1);
        library.Children.Add(tools);
        library.Children.Add(resultsArea);
        library.Children.Add(libraryStart);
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
        matches.Text = $"{result.GetProperty("count")} of {loaded.Count} {(loaded.Count == 1 ? "face" : "faces")}" +
            (pages > 1 ? $"  ·  {resultPage + 1} / {pages}" : "");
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
        var message = loaded.Count == 0
            ? RustyUi.Empty("\uE8D2", "Drop fonts or a folder here",
                "Browse local TTF, OTF, TTC or OTC files, or index installed Windows fonts. Previewing a face does not activate or install it.")
            : RustyUi.Empty("\uE721", "No matching faces", "Clear the filters in Library to browse all indexed faces.");
        var actions = RustyUi.Toolbar();
        if (view != View.Library) actions.Children.Add(Navigate("Open library", View.Library));
        else if (loaded.Count == 0)
        {
            actions.Children.Add(ActionButton("Add fonts…", AddFilesAsync, true));
            actions.Children.Add(ActionButton("Index installed", IndexInstalledAsync));
        }
        else actions.Children.Add(ActionButton("Clear filters", () => ApplyFiltersAsync(true)));
        if (Organizer.GetProperty("remembered").GetArrayLength() > 0)
            actions.Children.Add(ActionButton("Reopen saved paths", ReopenAsync));
        actions.HorizontalAlignment = HorizontalAlignment.Center;
        var empty = Column(message, actions);
        empty.MaxWidth = 490;
        return empty;
    }

    private async Task DrawDetailsAsync()
    {
        details.Children.Clear();
        detailScroll.ChangeView(null, 0, null);
        resultsArea.Visibility = ShowIf(HasFace);
        libraryStart.Visibility = ShowIf(!HasFace);
        if (!HasFace || selected == null)
        {
            libraryStart.Content = EmptyFace();
            return;
        }
        libraryStart.Content = null;
        details.Children.Add(FaceTitle(Text(face, "title")));
        details.Children.Add(await SwatchAsync(selected, Text(face, "title"), SampleSize, 3, LibraryProofWidth()));
        details.Children.Add(SelectionButtons(Navigate("Specimen", View.Specimen), Navigate("Glyphs", View.Glyphs),
            Navigate($"Compare ({comparisons.Count})", View.Compare)));
        details.Children.Add(Metadata());
    }

    private Panel SelectionButtons(params UIElement[] extra)
    {
        bool compared = selected != null && Compared(selected);
        bool favorite = selected != null && Favorite(selected);
        var star = ActionButton(favorite ? "★ Favorited" : "☆ Favorite", FavoriteAsync);
        var compare = ActionButton(compared ? "Compared" : "Compare +", CompareSelectedAsync);
        ToolTipService.SetToolTip(star, favorite ? "Remove favorite (Ctrl+D)" : "Add favorite (Ctrl+D)");
        ToolTipService.SetToolTip(compare, compared ? "Remove from comparison (Ctrl+E)" : "Add to comparison (Ctrl+E)");
        var buttons = RustyUi.Toolbar(star, compare, CollectMenu());
        foreach (var element in extra) buttons.Children.Add(element);
        return buttons;
    }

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
