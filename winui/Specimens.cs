using System.Text.Json;
using Microsoft.UI;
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
        Header = "Specimen", AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, MinHeight = 80,
        MaxHeight = 188, Text = Presets[0].Text, MaxLength = 1200
    };
    private readonly ComboBox sampleList = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly NumberBox fontSize = new()
    {
        Header = "Size (px)", Minimum = 12, Maximum = 120, Value = 44, Width = 104,
        SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Compact
    };
    private readonly NumberBox tracking = new()
    {
        Header = "Tracking (‰ em)", Minimum = -80, Maximum = 200, Value = 0, Width = 130,
        SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Compact
    };
    private readonly CheckBox kerning = new() { Content = "Kerning", IsChecked = true, MinWidth = 0 };
    private readonly CheckBox ligatures = new() { Content = "Ligatures", IsChecked = true, MinWidth = 0 };
    private readonly CheckBox reverse = new() { Content = "Reverse", MinWidth = 0 };
    private readonly CheckBox waterfall = new() { Content = "Size waterfall" };
    private readonly CheckBox pairs = new() { Content = "Side by side" };
    private readonly TextBlock refreshHint = Caption("");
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
        var load = Row(ActionButton("Use sample", ApplySampleAsync), sampleList, ActionButton("Save text", SaveSampleAsync));
        var controls = Strip(specimenSize, tracking, kerning, ligatures, reverse);
        var render = Row(Strip(waterfall, pairs), refreshHint, ActionButton("Preview", RefreshAsync, true));
        refreshHint.VerticalAlignment = VerticalAlignment.Center;
        proofDesk.Content = Column(proofHeading, specimenSample, load, controls, axesPanel, render, proofs);
        void Dirty()
        {
            refreshHint.Text = "Updating preview…";
            ScheduleStudioRefresh();
        }
        foreach (var toggle in new[] { kerning, ligatures, reverse, waterfall, pairs }) toggle.Click += (_, _) => Dirty();
        sample.BeforeTextChanging += (_, args) => args.Cancel = !FitsSample(args.NewText);
        sample.TextChanged += (_, _) => Dirty();
        tracking.ValueChanged += (_, _) => Dirty();
        fontSize.ValueChanged += (_, _) => Dirty();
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

    private int PreviewWidth(int padding) =>
        (int)Math.Clamp((PageSurface.ActualWidth > 0 ? PageSurface.ActualWidth : 900) - padding, 190, 1600);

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
        if (string.IsNullOrWhiteSpace(sample.Text)) return Card(Paragraph("Enter a specimen to preview this face."));
        int density = SampleDensity;
        bool inverted = reverse.IsChecked == true;
        JsonElement result;
        try
        {
            result = await RequestSwatchAsync(key, size, lineCount, width);
        }
        catch (PreviewException error) when (!error.Disconnected)
        {
            return Card(Paragraph(error.Message));
        }
        var image = new Image
        {
            Stretch = Stretch.Uniform, Source = await BitmapAsync(result.GetProperty("image")),
            Height = result.GetProperty("height").GetInt32() * 100.0 / density, HorizontalAlignment = HorizontalAlignment.Left
        };
        AutomationProperties.SetName(image, $"{title} · {size} px · {SampleText}");
        var surface = new Border
        {
            Child = image, Background = new SolidColorBrush(inverted ? Colors.Black : Colors.White),
            CornerRadius = new(8), Padding = new(10, 6, 10, 6)
        };
        string coverage = result.GetProperty("count").GetInt32() == 0
            ? "All characters mapped"
            : $"{result.GetProperty("count")} unmapped: {string.Join("  ", result.GetProperty("missing").EnumerateArray().Select(m => m.GetString()))}";
        if (!result.GetProperty("ink").GetBoolean()) coverage = "No outlines available for this text. " + coverage;
        if (result.GetProperty("clipped").GetBoolean()) coverage += "  ·  Preview clipped";
        return Column(surface, Paragraph($"{size} px  ·  {coverage}"));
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
        var editor = Column(Paragraph("Adjustments affect the rendered specimen and glyphs, not the local file or other apps."));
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
            var value = Label($"{slider.Value:0.##}");
            value.Width = 88;
            slider.ValueChanged += (_, _) =>
            {
                value.Text = $"{slider.Value:0.##}";
                values[index] = slider.Value;
                refreshHint.Text = "Updating preview…";
                ScheduleStudioRefresh();
            };
            editor.Children.Add(Row(value, slider, Caption($"{min:0.##}–{max:0.##}")));
        }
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
        refreshHint.Text = "";
        int width = PreviewWidth(55);
        if (compare)
        {
            var clear = ActionButton("Clear", () => WorkAsync("Clearing comparison…", () =>
            {
                comparisons.Clear();
                return Task.CompletedTask;
            }));
            clear.IsEnabled = comparisons.Count > 0;
            proofHeading.Children.Add(Row(Heading($"{comparisons.Count} of 8 faces"), new Grid(),
                Strip(Navigate("Choose faces", View.Library), Navigate("Collections", View.Collections), clear)));
            if (selected != null && HasFace && !Compared(selected) && comparisons.Count < 8)
                proofHeading.Children.Add(ActionButton($"Add selected · {Text(face, "title")}", CompareSelectedAsync));
            if (comparisons.Count == 0)
            {
                proofs.Children.Add(Card(Column(Heading("Compare the same text"), Paragraph("Choose Compare + on two or more faces in Library."),
                    Navigate("Choose faces", View.Library))));
                return;
            }
            bool paired = pairs.IsChecked == true;
            int cardWidth = (paired ? (width - 12) / 2 : width) - 46;
            FrameworkElement? first = null;
            for (int i = 0; i < comparisons.Count; i++)
            {
                int index = i;
                var entry = comparisons[i];
                var remove = IconButton("\uE711", "Remove from comparison");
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
                var card = Card(Column(Label(entry.Title), Caption(entry.Info),
                    await SwatchAsync(entry.Key, entry.Title, SampleSize, paired ? 3 : 2, cardWidth),
                    Strip(open, up, down, remove)));
                if (!paired) proofs.Children.Add(card);
                else if (first == null) first = card;
                else
                {
                    proofs.Children.Add(Pair(first, card));
                    first = null;
                }
            }
            if (first != null) proofs.Children.Add(Pair(first, new Grid()));
            return;
        }
        if (!HasFace || selected == null)
        {
            proofHeading.Children.Add(Card(EmptyFace()));
            return;
        }
        string title = Text(face, "title");
        proofHeading.Children.Add(FaceNavigation(title, View.Glyphs));
        proofHeading.Children.Add(Strip(SelectionButtons(), Navigate("Library", View.Library), Navigate("Compare", View.Compare)));
        DrawAxes();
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
        var panel = Column(Heading("Face details"), Paragraph(Text(face, "full")),
            Paragraph($"{face.GetProperty("outline")}  ·  {face.GetProperty("weight")}  ·  {face.GetProperty("width")}" +
                (face.GetProperty("mono").GetBoolean() ? "  ·  Monospace" : "") +
                (face.GetProperty("italic").GetBoolean() ? "  ·  Italic" : "")),
            Paragraph($"{face.GetProperty("glyphs")} glyphs  ·  {face.GetProperty("em")} units/em\n" +
                $"Ascender {face.GetProperty("ascender")}  ·  Descender {face.GetProperty("descender")}"),
            Paragraph($"PostScript: {Value(face, "postscript")}\nDesigner: {Value(face, "designer")}\n" +
                $"Maker: {Value(face, "maker")}\nVersion: {Value(face, "version")}\nEmbedding: {Value(face, "embedding")}"));
        string scripts = string.Join(", ", face.GetProperty("scripts").EnumerateArray().Select(s => s.GetString()));
        panel.Children.Add(Paragraph($"Representative scripts: {(scripts.Length > 0 ? scripts : "None")}"));
        panel.Children.Add(new Expander
        {
            Header = "License metadata", HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Content = Paragraph(Value(face, "license") + "\n\nCheck the actual license. Metadata and embedding flags do not grant permission.")
        });
        panel.Children.Add(Paragraph($"{face.GetProperty("source")}  ·  {face.GetProperty("bytes").GetInt64():N0} bytes  ·  " +
            $"Face {face.GetProperty("index").GetInt32() + 1} of {face.GetProperty("fileFaces")}\n{path}"));
        panel.Children.Add(Strip(CopyButton("Copy family", family), CopyButton("Copy path", path)));
        if (!face.GetProperty("installed").GetBoolean())
        {
            bool remembered = Organizer.GetProperty("remembered").EnumerateArray().Any(p => p.GetString() == path);
            if (OwnedResource(key) is string active)
                panel.Children.Add(ActionButton("Deactivate…", () => ResourceAsync("deactivate", active)));
            else
            {
                panel.Children.Add(ActionButton("Activate temporarily…", () => ResourceAsync("activate", key)));
                panel.Children.Add(ActionButton("Remove local file…", () => UnloadAsync(key, path)));
            }
            panel.Children.Add(remembered
                ? ActionButton("Forget path", () => OrganizeAsync(new { kind = "forget", path }))
                : ActionButton("Remember file path…", () => RememberAsync(key, path)));
            if (remembered && state.GetProperty("reopen").GetBoolean())
                panel.Children.Add(Caption("Reopens at launch. Adjust in Collections."));
        }
        return Card(panel);
    }
}
