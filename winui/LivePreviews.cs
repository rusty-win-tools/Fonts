using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.ApplicationModel.DataTransfer;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly DispatcherTimer liveClock = new() { Interval = TimeSpan.FromMilliseconds(350) };
    private readonly DispatcherTimer cardClock = new() { Interval = TimeSpan.FromMilliseconds(28) };
    private readonly Dictionary<Image, string> pendingCards = [];
    private readonly StackPanel libraryEditor = new() { Spacing = 8 };
    private readonly ContentControl librarySample = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly ContentControl specimenSample = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly ContentControl librarySize = new()
    {
        HorizontalContentAlignment = HorizontalAlignment.Stretch, MaxWidth = 140, HorizontalAlignment = HorizontalAlignment.Left
    };
    private readonly ContentControl specimenSize = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly DropDownButton quickSamples = new() { Content = "Samples" };
    private bool filterChanged, readingCard;
    private int cardGeneration;

    private void BindLivePreviews()
    {
        var actions = RustyUi.Toolbar(quickSamples, ActionButton("Save text", SaveSampleAsync));
        actions.VerticalAlignment = VerticalAlignment.Bottom;
        libraryEditor.Children.Add(RustyUi.Inset(Column(librarySample, WithActions(librarySize, actions, 312))));
        PageSurface.SizeChanged += (_, args) =>
        {
            if (args.PreviousSize.Width <= 0 || args.NewSize.Width == args.PreviousSize.Width) return;
            if (view is View.Library or View.Specimen or View.Compare && (HasFace || comparisons.Count != 0))
            {
                liveClock.Stop();
                liveClock.Start();
            }
        };
        liveClock.Tick += async (_, _) =>
        {
            if (busy) return;
            liveClock.Stop();
            if (view is not (View.Library or View.Specimen or View.Compare)) return;
            var target = view;
            bool filter = filterChanged && target == View.Library;
            filterChanged = false;
            var focused = FocusManager.GetFocusedElement(Root.XamlRoot) as TextBox;
            int caret = focused?.SelectionStart ?? 0, length = focused?.SelectionLength ?? 0;
            await GuardAsync(() => filter ? ApplyFiltersAsync(false) : RefreshAsync());
            if (target == view && focused is { IsLoaded: true } && (focused == sample || focused == search))
            {
                focused.Focus(FocusState.Programmatic);
                focused.Select(caret, length);
            }
        };
        cardClock.Tick += async (_, _) =>
        {
            if (busy || readingCard) return;
            cardClock.Stop();
            if (view != View.Library || pendingCards.Count == 0) return;
            var (image, key) = pendingCards.First();
            pendingCards.Remove(image);
            int generation = cardGeneration;
            readingCard = true;
            try
            {
                if (!image.IsLoaded || string.IsNullOrWhiteSpace(SampleText)) return;
                await GuardAsync(async () =>
                {
                    try
                    {
                        var result = await RequestSwatchAsync(key, SampleSize, 1,
                            PreviewWidth(image.ActualWidth > 0 ? image.ActualWidth : 264));
                        if (generation == cardGeneration && image.IsLoaded)
                            image.Source = await BitmapAsync(result.GetProperty("image"));
                    }
                    catch (PreviewException e) when (!e.Disconnected)
                    {
                        ToolTipService.SetToolTip(image, e.Message);
                    }
                });
            }
            finally
            {
                readingCard = false;
                if (pendingCards.Count > 0 && view == View.Library) cardClock.Start();
            }
        };
    }

    private void PlaceSampleEditor(View target)
    {
        liveClock.Stop();
        filterChanged = false;
        ResetCardQueue();
        librarySample.Content = specimenSample.Content = null;
        librarySize.Content = specimenSize.Content = null;
        if (target == View.Library)
        {
            librarySample.Content = sample;
            librarySize.Content = fontSize;
        }
        else if (target is View.Specimen or View.Compare)
        {
            specimenSample.Content = sample;
            specimenSize.Content = fontSize;
        }
    }

    private void PopulateQuickSamples()
    {
        var menu = new MenuFlyout();
        for (int i = 0; i < sampleList.Items.Count; i++)
        {
            int index = i;
            var item = new MenuFlyoutItem { Text = sampleList.Items[i].ToString() ?? "" };
            item.Click += async (_, _) =>
            {
                sampleList.SelectedIndex = index;
                await GuardAsync(ApplySampleAsync);
            };
            menu.Items.Add(item);
        }
        quickSamples.Flyout = menu;
    }

    private void ScheduleStudioRefresh(bool filter = false)
    {
        if (busy || view is not (View.Library or View.Specimen or View.Compare)) return;
        filterChanged |= filter;
        liveClock.Stop();
        liveClock.Start();
    }

    private void ResetCardQueue()
    {
        cardGeneration++;
        cardClock.Stop();
        pendingCards.Clear();
    }

    private void OpenFace(string key, View target)
    {
        if (busy || !loaded.Contains(key)) return;
        Select(key);
        GoTo((int)target);
    }

    private StackPanel FaceCard(JsonElement item)
    {
        int generation = cardGeneration;
        string key = Text(item, "key"), title = Text(item, "title");
        bool starred = item.GetProperty("favorite").GetBoolean();
        string origin = item.GetProperty("active").GetBoolean() ? "Active" : Text(item, "source");
        string variable = item.GetProperty("variable").GetBoolean() ? " · Variable" : "";
        string mono = item.GetProperty("mono").GetBoolean() ? " · Mono" : "";
        var favorite = IconButton(starred ? "\uE735" : "\uE734", starred ? $"Remove {title} from favorites" : $"Favorite {title}");
        var compare = IconButton(Compared(key) ? "\uE73E" : "\uE710", Compared(key) ? $"Remove {title} from comparison" : $"Add {title} to comparison");
        favorite.Click += async (_, _) => await GuardAsync(() => OrganizeAsync(new { kind = "favorite", key }));
        compare.Click += async (_, _) => await GuardAsync(() => ToggleComparisonAsync(item));
        var image = new Image { Height = Math.Ceiling(SampleSize * 1.42), Stretch = Stretch.Uniform };
        AutomationProperties.SetName(image, $"{title} · {SampleText}");
        image.Loaded += (_, _) =>
        {
            if (generation != cardGeneration || image.Source != null) return;
            pendingCards[image] = key;
            cardClock.Start();
        };
        image.Unloaded += (_, _) => pendingCards.Remove(image);
        var swatch = RustyUi.Inset(image);
        swatch.Padding = new Thickness(3);
        swatch.Visibility = ShowIf(!string.IsNullOrWhiteSpace(SampleText));
        var name = RustyUi.Cell(title);
        name.Style = StyleFor("SectionTitle");
        var info = RustyUi.Cell($"{origin} · {item.GetProperty("weight")} · {item.GetProperty("outline")}{variable}{mono}", muted: true);
        var count = RustyUi.Cell($"{item.GetProperty("glyphs")} glyphs", numeric: true, muted: true);
        var card = Column(Row(favorite, name, compare), swatch, RustyUi.Cells((info, 2), (count, 1)));
        card.Spacing = 4;
        AutomationProperties.SetName(card, title);
        ToolTipService.SetToolTip(card, $"{Text(item, "path")}\n{item.GetProperty("glyphs")} glyphs");
        var menu = new MenuFlyout();
        void Add(string label, Func<Task> run)
        {
            var command = new MenuFlyoutItem { Text = label };
            command.Click += async (_, _) => await GuardAsync(run);
            menu.Items.Add(command);
        }
        Add("Inspect specimen", () => { OpenFace(key, View.Specimen); return Task.CompletedTask; });
        Add("Browse glyphs", () => { OpenFace(key, View.Glyphs); return Task.CompletedTask; });
        Add("Copy family name", () =>
        {
            var package = new DataPackage();
            package.SetText(Text(item, "family"));
            Clipboard.SetContent(package);
            Notify("Family name copied.", InfoBarSeverity.Success);
            return Task.CompletedTask;
        });
        Add("Add to collection…", () => { OpenFace(key, View.Collections); return Task.CompletedTask; });
        if (!item.GetProperty("installed").GetBoolean())
        {
            if (OwnedResource(key) is string active) Add("Deactivate…", () => ResourceAsync("deactivate", active));
            else Add("Activate temporarily…", () => ResourceAsync("activate", key));
        }
        card.ContextFlyout = menu;
        return card;
    }

    private Grid FaceNavigation(string title, View other)
    {
        var previous = IconButton("\uE76B", "Previous filtered face (Alt+Left)");
        var next = IconButton("\uE76C", "Next filtered face (Alt+Right)");
        previous.Click += async (_, _) => await GuardAsync(() => StepAsync(-1));
        next.Click += async (_, _) => await GuardAsync(() => StepAsync(1));
        var name = RustyUi.Cell(title);
        name.Style = StyleFor("SectionTitle");
        return Row(RustyUi.Toolbar(previous, next), name, Navigate(other == View.Specimen ? "Specimen" : "Glyphs", other));
    }

    partial void OnPreviewClosed()
    {
        liveClock.Stop();
        ResetCardQueue();
    }
}
