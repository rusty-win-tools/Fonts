using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly Grid glyphDesk = new() { RowSpacing = 12 };
    private readonly ScrollViewer glyphBar = Scroll();
    private readonly ScrollViewer glyphInspector = Scroll();
    private readonly StackPanel glyphHeader = new() { Spacing = 8 };
    private readonly TextBox glyphQuery = new() { PlaceholderText = "Character or U+00E9", MaxLength = 12 };
    private readonly ComboBox block = new() { MinWidth = 0, HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly TextBlock glyphStatus = Hint("");
    private readonly ScrollViewer glyphScroll = Scroll();
    private readonly StackPanel glyphDetail = new() { Spacing = 8 };
    private readonly Button glyphBack = IconButton("\uE76B", "Previous glyph page");
    private readonly Button glyphNext = IconButton("\uE76C", "Next glyph page");
    private int glyphPage;

    private void BuildGlyphDesk()
    {
        AutomationProperties.SetName(glyphQuery, "Find a Unicode character or code point");
        AutomationProperties.SetName(block, "Unicode block");
        glyphQuery.KeyDown += async (_, e) =>
        {
            if (e.Key != VirtualKey.Enter) return;
            e.Handled = true;
            await GuardAsync(() => ShowGlyphPageAsync(0));
        };
        block.SelectionChanged += async (_, _) =>
        {
            if (busy || block.SelectedIndex < 0 || view != View.Glyphs) return;
            glyphQuery.Text = "";
            await GuardAsync(() => ShowGlyphPageAsync(0));
        };
        glyphBack.Click += async (_, _) => await GuardAsync(() => ShowGlyphPageAsync(glyphPage - 1));
        glyphNext.Click += async (_, _) => await GuardAsync(() => ShowGlyphPageAsync(glyphPage + 1));
        glyphStatus.VerticalAlignment = VerticalAlignment.Center;
        glyphStatus.TextAlignment = TextAlignment.Center;
        var clear = ActionButton("Clear", () =>
        {
            glyphQuery.Text = "";
            if (block.SelectedIndex == 0) return ShowGlyphPageAsync(0);
            block.SelectedIndex = 0;
            return Task.CompletedTask;
        });
        var search = Row(ActionButton("Find", () => ShowGlyphPageAsync(0), true), glyphQuery, clear);
        var filters = RustyUi.Pair(block, search, 505, .65);
        var paging = Row(glyphBack, glyphStatus, glyphNext);
        glyphBar.Content = Column(glyphHeader, RustyUi.Pair(filters, paging, 962, 1.35));
        glyphInspector.Content = RustyUi.Inset(glyphDetail);
        glyphBar.Padding = glyphInspector.Padding = glyphScroll.Padding = new Thickness(0, 0, 12, 0);
        glyphDesk.SizeChanged += (_, args) =>
        {
            glyphBar.MaxHeight = args.NewSize.Height * .42;
            glyphInspector.MaxHeight = args.NewSize.Height * .3;
        };
        FrameworkElement[] layout = [glyphBar, glyphScroll, glyphInspector];
        for (int i = 0; i < layout.Length; ++i)
        {
            glyphDesk.RowDefinitions.Add(new() { Height = i == 1 ? new GridLength(1, GridUnitType.Star) : GridLength.Auto });
            Grid.SetRow(layout[i], i);
            glyphDesk.Children.Add(layout[i]);
        }
    }

    private Task ShowGlyphPageAsync(int page) => WorkAsync("Inspecting Unicode mappings…", () =>
    {
        glyphPage = Math.Max(0, page);
        return Task.CompletedTask;
    });

    private async Task DrawGlyphsAsync()
    {
        glyphHeader.Children.Clear();
        glyphDetail.Children.Clear();
        glyphScroll.Content = null;
        glyphStatus.Text = "";
        glyphBack.IsEnabled = glyphNext.IsEnabled = false;
        glyphBar.Visibility = ShowIf(HasFace);
        glyphInspector.Visibility = Visibility.Collapsed;
        if (!HasFace || selected == null)
        {
            glyphScroll.Content = EmptyFace();
            return;
        }
        var actions = SelectionButtons();
        if (!face.GetProperty("installed").GetBoolean())
        {
            string key = selected;
            if (OwnedResource(key) is string active)
                actions.Children.Add(ActionButton("Deactivate…", () => ResourceAsync("deactivate", active)));
            else actions.Children.Add(ActionButton("Activate temporarily…", () => ResourceAsync("activate", key)));
        }
        glyphHeader.Children.Add(WithActions(FaceNavigation(Text(face, "title"), View.Specimen), actions, 920));
        variations.TryGetValue(selected, out var axes);
        var reply = await CompleteAsync(new
        {
            op = "glyphs", key = selected, block = Math.Max(0, block.SelectedIndex), query = glyphQuery.Text, page = glyphPage, axes
        });
        if (!reply.TryGetProperty("grid", out var grid))
        {
            glyphStatus.Text = "Lookup stopped. Choose Find to retry.";
            return;
        }
        glyphPage = grid.GetProperty("page").GetInt32();
        int pages = grid.GetProperty("pages").GetInt32();
        glyphBack.IsEnabled = glyphPage > 0;
        glyphNext.IsEnabled = glyphPage + 1 < pages;
        string suffix = grid.GetProperty("capped").GetBoolean() ? "+" : "";
        glyphStatus.Text = $"{grid.GetProperty("count")} matches  ·  {grid.GetProperty("total")}{suffix} Unicode mappings" +
            (pages > 0 ? $"  ·  Page {glyphPage + 1} of {pages}" : "");
        if (pages == 0)
        {
            glyphScroll.Content = RustyUi.Empty("\uE721", "No matching glyphs",
                "This face has no mapping for that character or block. Clear the search or choose a different face. No fallback face is substituted.");
            return;
        }
        var cells = new List<FrameworkElement>();
        Button? activeCell = null;
        foreach (var entry in grid.GetProperty("entries").EnumerateArray())
        {
            var source = await BitmapAsync(entry.GetProperty("image"));
            var image = new Image { Source = source, Height = 66, Stretch = Stretch.Uniform };
            var caption = RustyUi.Cell(Text(entry, "code"));
            caption.FontSize = 12;
            caption.TextAlignment = TextAlignment.Center;
            var item = Column(image, caption);
            item.Spacing = 4;
            var button = new Button
            {
                Content = item, Padding = new(4), HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Stretch
            };
            AutomationProperties.SetName(button, $"{Text(entry, "code")}, glyph {entry.GetProperty("id")}");
            button.Click += (_, _) =>
            {
                activeCell?.ClearValue(FrameworkElement.StyleProperty);
                activeCell = button;
                button.Style = StyleFor("AccentButtonStyle");
                ChooseGlyph(entry, source);
            };
            cells.Add(button);
        }
        var atlas = RustyUi.Tiles(cells, 82, 10);
        atlas.MaxWidth = cells.Count * 132;
        glyphScroll.Content = atlas;
        glyphScroll.ChangeView(null, 0, null);
        glyphDetail.Children.Add(Hint("Select a glyph to inspect its metrics, copy its character or add it to the specimen."));
        glyphInspector.Visibility = Visibility.Visible;
        glyphInspector.ChangeView(null, 0, null);
    }

    private void ChooseGlyph(JsonElement glyph, ImageSource source)
    {
        string character = Text(glyph, "character"), code = Text(glyph, "code");
        glyphDetail.Children.Clear();
        var preview = new Image { Source = source, Height = 48, Stretch = Stretch.Uniform };
        AutomationProperties.SetName(preview, $"Selected glyph {code}");
        var label = RustyUi.Cell(code);
        label.TextAlignment = TextAlignment.Center;
        var swatch = Column(preview, label);
        swatch.Spacing = 2;
        var metrics = Column(Datum("Glyph ID", glyph.GetProperty("id").ToString(), true),
            Datum("Default advance (font units)", glyph.GetProperty("advance").ToString(), true));
        metrics.VerticalAlignment = VerticalAlignment.Center;
        metrics.Spacing = 4;
        var info = RustyUi.Cells((swatch, 1), (metrics, 2.4));
        var actions = RustyUi.Toolbar(CopyButton("Copy character", character), CopyButton("Copy code", code),
            ActionButton("Add to specimen", () =>
            {
                if (!FitsSample(SampleText + character))
                    throw new InvalidOperationException("Shorten the specimen before adding a character.");
                sample.Text += character;
                Notify($"{code} appended to the specimen.", InfoBarSeverity.Success);
                return Task.CompletedTask;
            }));
        actions.VerticalAlignment = VerticalAlignment.Center;
        glyphDetail.Children.Add(WithActions(info, actions, 720));
        glyphInspector.ChangeView(null, 0, null);
    }
}
