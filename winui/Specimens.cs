using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Storage.Streams;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private static readonly (string Name, string Text)[] Presets =
    [
        ("Sentence", "Bright ideas, bold letters. 0123456789"),
        ("Alphabet", "ABCDEFGHIJKLMNOPQRSTUVWXYZ\nabcdefghijklmnopqrstuvwxyz"),
        ("Numerals", "0123456789   $8,420.15   −12.5%   09:45"),
        ("Spacing", "AVATAR   To   Wa   Yo   fi   ffi   office   affable"),
        ("Code", "fn scale(px: f32) -> f32 { px * 1.25 }"),
        ("Languages", "Café · Straße · Łódź\nΑθήνα · Москва\nمرحبا بالعالم\n東京 · 서울")
    ];
    private readonly ScrollViewer proofDesk = Scroll();
    private readonly StackPanel proofHeading = new() { Spacing = 8 };
    private readonly StackPanel axesPanel = new() { Spacing = 10 };
    private readonly StackPanel proofs = new() { Spacing = 12 };
    private readonly TextBox sample = new()
    {
        Header = "Sample text", AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, MinHeight = 80,
        MaxHeight = 188, Text = Presets[0].Text, MaxLength = 1200
    };
    private readonly ComboBox sampleList = new() { Header = "Built-in or saved sample", MinWidth = 0, HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly NumberBox fontSize = new()
    {
        Header = "Size (px)", Minimum = 12, Maximum = 120, Value = 44, MinWidth = 104,
        SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Compact
    };
    private readonly NumberBox tracking = new()
    {
        Header = "Tracking (‰ em)", Minimum = -80, Maximum = 200, Value = 0, MinWidth = 116,
        SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Compact
    };
    private readonly CheckBox kerning = new() { Content = "Kerning", IsChecked = true, MinWidth = 0 };
    private readonly CheckBox ligatures = new() { Content = "Ligatures", IsChecked = true, MinWidth = 0 };
    private readonly CheckBox reverse = new() { Content = "Reverse", MinWidth = 0 };
    private readonly CheckBox waterfall = new() { Content = "Size waterfall", MinWidth = 0 };
    private readonly CheckBox pairs = new() { Content = "Side by side", MinWidth = 0 };
    private readonly TextBlock refreshHint = Hint("");
    private bool axesExpanded;
    private string SampleText => sample.Text.ReplaceLineEndings("\n");
    private int SampleSize => double.IsFinite(fontSize.Value) ? (int)Math.Round(fontSize.Value) : 44;
    private int SampleDensity => (int)Math.Clamp(Math.Round(Root.XamlRoot.RasterizationScale * 100), 100, 200);
    private static bool FitsSample(string text) => text.ReplaceLineEndings("\n").EnumerateRunes().Count() <= 600;
    private bool CustomSample => SampleText.Length != 0 && !Presets.Any(p => p.Text == SampleText)
        && !Samples.EnumerateArray().Any(s => s.GetString() == SampleText);

    private void BuildProofDesk()
    {
        AutomationProperties.SetName(sampleList, "Built-in and saved specimens");
        ToolTipService.SetToolTip(sample, "Enter up to 600 characters. The preview updates as you type.");
        ToolTipService.SetToolTip(reverse, "Show light lettering on a dark proof");
        ToolTipService.SetToolTip(waterfall, "Compare the selected face at 16, 24, 36, 54 and 72 px");
        ToolTipService.SetToolTip(pairs, "Arrange proofs in two columns when space permits");
        var load = Column(sampleList, RustyUi.Toolbar(ActionButton("Use sample", ApplySampleAsync), ActionButton("Save text", SaveSampleAsync)));
        specimenSample.VerticalContentAlignment = VerticalAlignment.Stretch;
        var editor = RustyUi.Pair(specimenSample, load, 625, 1.7);
        var measures = RustyUi.Tiles(new FrameworkElement[] { specimenSize, tracking }, 124, 2);
        refreshHint.VerticalAlignment = VerticalAlignment.Center;
        var switches = RustyUi.Toolbar(kerning, ligatures, reverse, waterfall, pairs, ActionButton("Preview", RefreshAsync, true), refreshHint);
        switches.VerticalAlignment = VerticalAlignment.Bottom;
        var controls = RustyUi.Pair(measures, switches, 625, .76);
        proofDesk.Content = Column(proofHeading, RustyUi.Inset(Column(editor, controls)), axesPanel, proofs);
        foreach (var toggle in new[] { kerning, ligatures, reverse, waterfall, pairs }) toggle.Click += (_, _) => MarkProofDirty();
        sample.BeforeTextChanging += (_, args) => args.Cancel = !FitsSample(args.NewText);
        sample.TextChanged += (_, _) => MarkProofDirty();
        tracking.ValueChanged += (_, _) => MarkProofDirty();
        fontSize.ValueChanged += (_, _) => MarkProofDirty();
    }

    private void MarkProofDirty()
    {
        refreshHint.Text = "Updating preview…";
        refreshHint.Visibility = Visibility.Visible;
        ScheduleStudioRefresh();
    }

    private void PopulateSamples()
    {
        int index = Math.Max(0, sampleList.SelectedIndex);
        sampleList.ItemsSource = Presets.Select(p => p.Name).Concat(Samples.EnumerateArray()
            .Select(s => $"Saved: {s.GetString()?.Split('\n')[0]}")).ToArray();
        sampleList.SelectedIndex = index < sampleList.Items.Count ? index : 0;
        PopulateQuickSamples();
    }

    private Task ApplySampleAsync() => WorkAsync("Loading specimen…", async () =>
    {
        int index = sampleList.SelectedIndex;
        if (index < 0) throw new InvalidOperationException("Choose a specimen first.");
        string text = index < Presets.Length ? Presets[index].Text : Samples[index - Presets.Length].GetString() ?? "";
        if (CustomSample && !await ConfirmAsync("Replace specimen?", "Your current text has not been saved.", "Replace")) return;
        sample.Text = text;
    });

    private Task SaveSampleAsync() => OrganizeAsync(new { kind = "save_sample", text = SampleText });

    private static int PreviewWidth(double width) => (int)Math.Clamp(width, 120, 1600);

    private static async Task<BitmapImage> BitmapAsync(JsonElement png)
    {
        using var stream = new InMemoryRandomAccessStream();
        using (var writer = new DataWriter(stream))
        {
            writer.WriteBytes(png.GetBytesFromBase64());
            await writer.StoreAsync();
            writer.DetachStream();
        }
        stream.Seek(0);
        var bitmap = new BitmapImage();
        await bitmap.SetSourceAsync(stream);
        return bitmap;
    }

    private Task<JsonElement> RequestSwatchAsync(string key, int size, int lineCount, int width)
    {
        variations.TryGetValue(key, out var axes);
        return CallAsync(new
        {
            op = "proof", key, text = SampleText, size, width, density = SampleDensity, rows = lineCount, axes,
            tracking = double.IsFinite(tracking.Value) ? (int)Math.Round(tracking.Value) : 0,
            kern = kerning.IsChecked == true, ligatures = ligatures.IsChecked == true, reverse = reverse.IsChecked == true
        });
    }

    private async Task<FrameworkElement> SwatchAsync(string key, string title, int size, int lineCount, int width)
    {
        if (string.IsNullOrWhiteSpace(sample.Text)) return RustyUi.Inset(Hint("Enter sample text or choose a saved specimen to see this face."));
        int density = SampleDensity;
        JsonElement result;
        try
        {
            result = await RequestSwatchAsync(key, size, lineCount, width);
        }
        catch (PreviewException error) when (!error.Disconnected)
        {
            return RustyUi.Inset(Paragraph(error.Message));
        }
        var image = new Image
        {
            Stretch = Stretch.Uniform, Source = await BitmapAsync(result.GetProperty("image")),
            Height = result.GetProperty("height").GetInt32() * 100.0 / density, HorizontalAlignment = HorizontalAlignment.Left
        };
        AutomationProperties.SetName(image, $"{title} · {size} px · {SampleText}");
        var surface = RustyUi.Inset(image);
        surface.Padding = new Thickness(10, 6, 10, 6);
        string coverage = result.GetProperty("count").GetInt32() == 0
            ? "All characters mapped"
            : $"{result.GetProperty("count")} unmapped: {string.Join("  ", result.GetProperty("missing").EnumerateArray().Select(m => m.GetString()))}";
        if (!result.GetProperty("ink").GetBoolean()) coverage = "No outlines available for this text. " + coverage;
        if (result.GetProperty("clipped").GetBoolean()) coverage += "  ·  Preview clipped";
        return Column(surface, RustyUi.Cells((Hint(coverage), 4), (RustyUi.Cell($"{size} px", numeric: true), 1)));
    }

    private void DrawAxes()
    {
        var axes = face.GetProperty("axes");
        if (selected == null || axes.GetArrayLength() == 0) return;
        string key = selected;
        if (!variations.TryGetValue(key, out var values))
        {
            values = axes.EnumerateArray().Select(a => a.GetProperty("default").GetDouble()).ToArray();
            variations.Add(key, values);
        }
        var editor = Column(Hint("Adjustments affect the rendered specimen and glyphs, not the local file or other apps."));
        var sliders = new List<FrameworkElement>();
        for (int i = 0; i < axes.GetArrayLength(); ++i)
        {
            int index = i;
            var axis = axes[i];
            double min = axis.GetProperty("min").GetDouble(), max = axis.GetProperty("max").GetDouble();
            var slider = new Slider
            {
                Header = $"{Text(axis, "name")} · {Text(axis, "tag")}", Minimum = min, Maximum = max,
                StepFrequency = (max - min) / 400, Value = values[i]
            };
            var value = RustyUi.Cell($"{slider.Value:0.##}", numeric: true);
            slider.ValueChanged += (_, _) =>
            {
                value.Text = $"{slider.Value:0.##}";
                values[index] = slider.Value;
                MarkProofDirty();
            };
            var range = Hint($"{min:0.##} – {max:0.##}");
            var control = Column(slider, range);
            control.Spacing = 0;
            sliders.Add(RustyUi.Cells((control, 3), (value, 1)));
        }
        editor.Children.Add(RustyUi.Tiles(sliders, 275, 2));
        editor.Children.Add(ActionButton("Reset axes", () =>
        {
            variations.Remove(key);
            return RefreshAsync();
        }));
        var expander = new Expander
        {
            Header = "Variable axes", Content = editor, IsExpanded = axesExpanded, HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch
        };
        expander.Expanding += (_, _) => axesExpanded = true;
        expander.Collapsed += (_, _) => axesExpanded = false;
        axesPanel.Children.Add(expander);
    }

    private async Task DrawProofDeskAsync(bool compare)
    {
        proofHeading.Children.Clear();
        axesPanel.Children.Clear();
        proofs.Children.Clear();
        waterfall.Visibility = ShowIf(!compare);
        pairs.Visibility = ShowIf(compare);
        refreshHint.Visibility = Visibility.Collapsed;
        double available = SurfaceWidth - 12;
        if (compare)
        {
            var clear = ActionButton("Clear", () => WorkAsync("Clearing comparison…", () =>
            {
                comparisons.Clear();
                return Task.CompletedTask;
            }));
            clear.IsEnabled = comparisons.Count > 0;
            proofHeading.Children.Add(WithActions(Heading($"{comparisons.Count} of 8 faces"),
                RustyUi.Toolbar(Navigate("Choose faces", View.Library), Navigate("Collections", View.Collections), clear)));
            if (selected != null && HasFace && !Compared(selected) && comparisons.Count < 8)
                proofHeading.Children.Add(WithActions(Paragraph($"Selected: {Text(face, "title")}"), ActionButton("Add selected", CompareSelectedAsync), 365));
            if (comparisons.Count == 0)
            {
                proofs.Children.Add(RustyUi.Empty("\uE8A9", "Compare the same text",
                    "Choose faces in Library and use Compare + to add up to eight. Each proof uses the same text, size and spacing."));
                return;
            }
            const double minCard = 320;
            bool paired = pairs.IsChecked == true && comparisons.Count > 1 && available >= minCard * 2 + 12;
            int cardWidth = PreviewWidth((paired ? (available - 12) / 2 : available) - 54);
            var cards = new List<FrameworkElement>();
            for (int i = 0; i < comparisons.Count; i++)
            {
                int index = i;
                var entry = comparisons[i];
                var remove = IconButton("\uE711", $"Remove {entry.Title} from comparison");
                remove.Click += async (_, _) => await GuardAsync(() => WorkAsync("Removing face…", () =>
                {
                    comparisons.RemoveAll(f => f.Key == entry.Key);
                    return Task.CompletedTask;
                }));
                var open = ActionButton("Inspect", () =>
                {
                    OpenFace(entry.Key, View.Specimen);
                    return Task.CompletedTask;
                });
                var up = IconButton("\uE74A", "Move comparison earlier");
                var down = IconButton("\uE74B", "Move comparison later");
                up.IsEnabled = index > 0;
                down.IsEnabled = index + 1 < comparisons.Count;
                up.Click += async (_, _) => await GuardAsync(() => MoveComparisonAsync(index, index - 1));
                down.Click += async (_, _) => await GuardAsync(() => MoveComparisonAsync(index, index + 1));
                var card = Card(Column(FaceTitle(entry.Title), Hint(entry.Info),
                    await SwatchAsync(entry.Key, entry.Title, SampleSize, paired ? 3 : 2, cardWidth),
                    RustyUi.Toolbar(open, up, down, remove)));
                cards.Add(card);
            }
            proofs.Children.Add(RustyUi.Tiles(cards, minCard, pairs.IsChecked == true ? 2 : 1));
            return;
        }
        if (!HasFace || selected == null)
        {
            proofHeading.Children.Add(EmptyFace());
            return;
        }
        string title = Text(face, "title");
        proofHeading.Children.Add(WithActions(FaceNavigation(title, View.Glyphs),
            SelectionButtons(Navigate("Library", View.Library), Navigate("Compare", View.Compare)), 910));
        DrawAxes();
        int width = PreviewWidth(available - 20);
        proofs.Children.Add(await SwatchAsync(selected, title, SampleSize, SampleText.Length > 90 ? 5 : 3, width));
        if (waterfall.IsChecked == true)
        {
            foreach (int size in new[] { 16, 24, 36, 54, 72 })
                proofs.Children.Add(await SwatchAsync(selected, title, size, 1, width));
        }
        proofs.Children.Add(Metadata());
    }

    private Task MoveComparisonAsync(int from, int to) => WorkAsync("Reordering comparison…", () =>
    {
        if (from >= 0 && from < comparisons.Count && to >= 0 && to < comparisons.Count)
            (comparisons[from], comparisons[to]) = (comparisons[to], comparisons[from]);
        return Task.CompletedTask;
    });

    private Border Metadata()
    {
        static string Value(JsonElement face, string key) => Text(face, key) is { Length: > 0 } value ? value : "—";
        string family = Text(face, "family");
        string path = Text(face, "path");
        string key = Text(face, "key");
        var metrics = new[]
        {
            Datum("Glyphs", $"{face.GetProperty("glyphs").GetInt32():N0}", true),
            Datum("Units / em", $"{face.GetProperty("em").GetInt32():N0}", true),
            Datum("Ascender", $"{face.GetProperty("ascender").GetInt32():N0}", true),
            Datum("Descender", $"{face.GetProperty("descender").GetInt32():N0}", true)
        };
        string full = Text(face, "full");
        var panel = Column(Heading("Face details"));
        if (!string.IsNullOrWhiteSpace(full) && full != Text(face, "title")) panel.Children.Add(Paragraph(full));
        panel.Children.Add(Hint($"{face.GetProperty("outline")}  ·  Weight {face.GetProperty("weight")}  ·  {face.GetProperty("width")}" +
                (face.GetProperty("mono").GetBoolean() ? "  ·  Monospace" : "") +
                (face.GetProperty("italic").GetBoolean() ? "  ·  Italic" : "")));
        panel.Children.Add(RustyUi.Inset(RustyUi.Tiles(metrics, 146, 4)));
        panel.Children.Add(Datum("PostScript", Value(face, "postscript")));
        panel.Children.Add(Datum("Designer", Value(face, "designer")));
        panel.Children.Add(Datum("Maker", Value(face, "maker")));
        panel.Children.Add(Datum("Version", Value(face, "version")));
        panel.Children.Add(Datum("Embedding", Value(face, "embedding")));
        string scripts = string.Join(", ", face.GetProperty("scripts").EnumerateArray().Select(s => s.GetString()));
        panel.Children.Add(Datum("Script samples", scripts.Length > 0 ? scripts : "None"));
        panel.Children.Add(new Expander
        {
            Header = "License metadata", HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Content = Paragraph(Value(face, "license") + "\n\nCheck the actual license. Metadata and embedding flags do not grant permission.")
        });
        var location = Paragraph(path);
        location.IsTextSelectionEnabled = true;
        panel.Children.Add(Hint($"{face.GetProperty("source")}  ·  {face.GetProperty("bytes").GetInt64():N0} bytes  ·  " +
            $"Face {face.GetProperty("index").GetInt32() + 1} of {face.GetProperty("fileFaces")}"));
        panel.Children.Add(location);
        var actions = RustyUi.Toolbar(CopyButton("Copy family", family), CopyButton("Copy path", path));
        panel.Children.Add(actions);
        if (!face.GetProperty("installed").GetBoolean())
        {
            bool remembered = Organizer.GetProperty("remembered").EnumerateArray().Any(p => p.GetString() == path);
            if (OwnedResource(key) is string active)
                actions.Children.Add(ActionButton("Deactivate…", () => ResourceAsync("deactivate", active)));
            else
            {
                actions.Children.Add(ActionButton("Activate temporarily…", () => ResourceAsync("activate", key)));
                actions.Children.Add(ActionButton("Remove local file…", () => UnloadAsync(key, path)));
            }
            actions.Children.Add(remembered
                ? ActionButton("Forget path", () => OrganizeAsync(new { kind = "forget", path }))
                : ActionButton("Remember file path…", () => RememberAsync(key, path)));
            if (remembered && state.GetProperty("reopen").GetBoolean())
                panel.Children.Add(Hint("Reopens at launch. Adjust in Collections."));
        }
        return Card(panel);
    }
}
