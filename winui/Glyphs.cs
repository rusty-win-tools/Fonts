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
    private readonly StackPanel glyphHeader = new() { Spacing = 8 };
    private readonly TextBox glyphQuery = new() { PlaceholderText = "Character or U+00E9", MaxLength = 12 };
    private readonly ComboBox block = new() { Width = 190 };
    private readonly TextBlock glyphStatus = Caption("");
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
        var filters = Row(block, glyphQuery, Strip(ActionButton("Find", () => ShowGlyphPageAsync(0), true),
            ActionButton("Clear", () =>
            {
                glyphQuery.Text = "";
                if (block.SelectedIndex == 0) return ShowGlyphPageAsync(0);
                block.SelectedIndex = 0;
                return Task.CompletedTask;
            })));
        var paging = Row(glyphBack, glyphStatus, glyphNext);
        FrameworkElement[] layout = [glyphHeader, filters, paging, glyphScroll, glyphDetail];
        for (int i = 0; i < layout.Length; ++i)
        {
            glyphDesk.RowDefinitions.Add(new() { Height = i == 3 ? new GridLength(1, GridUnitType.Star) : GridLength.Auto });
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
        if (!HasFace || selected == null)
        {
            glyphScroll.Content = Card(EmptyFace());
            return;
        }
        glyphHeader.Children.Add(FaceNavigation(Text(face, "title"), View.Specimen));
        var actions = SelectionButtons();
        if (!face.GetProperty("installed").GetBoolean())
        {
            string key = selected;
            if (OwnedResource(key) is string active)
                actions.Children.Add(ActionButton("Deactivate…", () => ResourceAsync("deactivate", active)));
            else actions.Children.Add(ActionButton("Activate temporarily…", () => ResourceAsync("activate", key)));
        }
        glyphHeader.Children.Add(actions);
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
            glyphScroll.Content = Card(Paragraph("This face has no mapping for that character or block. No fallback face is substituted."));
            return;
        }
        var cells = new Grid { ColumnSpacing = 6, RowSpacing = 6 };
        for (int i = 0; i < 8; ++i) cells.ColumnDefinitions.Add(new());
        int position = 0;
        Button? activeCell = null;
        foreach (var entry in grid.GetProperty("entries").EnumerateArray())
        {
            if (position % 8 == 0) cells.RowDefinitions.Add(new() { Height = GridLength.Auto });
            var image = new Image { Source = await BitmapAsync(entry.GetProperty("image")), Height = 66, Stretch = Stretch.Uniform };
            var caption = Caption(Text(entry, "code"));
            caption.FontSize = 11;
            caption.HorizontalAlignment = HorizontalAlignment.Center;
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
                ChooseGlyph(entry);
            };
            Grid.SetColumn(button, position % 8);
            Grid.SetRow(button, position / 8);
            cells.Children.Add(button);
            ++position;
        }
        glyphScroll.Content = cells;
        glyphScroll.ChangeView(null, 0, null);
        glyphDetail.Children.Add(Paragraph("Select a glyph to inspect it, copy its character or add it to the specimen."));
    }

    private void ChooseGlyph(JsonElement glyph)
    {
        string character = Text(glyph, "character"), code = Text(glyph, "code");
        glyphDetail.Children.Clear();
        glyphDetail.Children.Add(Paragraph($"{code}  ·  Glyph ID {glyph.GetProperty("id")}  ·  Default advance {glyph.GetProperty("advance")} font units"));
        glyphDetail.Children.Add(Strip(CopyButton("Copy character", character), CopyButton("Copy code", code),
            ActionButton("Add to specimen", () =>
            {
                if (!FitsSample(SampleText + character))
                    throw new InvalidOperationException("Shorten the specimen before adding a character.");
                sample.Text += character;
                Notify($"{code} appended to the specimen.", InfoBarSeverity.Success);
                return Task.CompletedTask;
            })));
    }
}
