using System.Globalization;
using Gilzoide.FlexUi;
using Gilzoide.FlexUi.Yoga;
using RebirthClient.Common.Localization;
using RebirthClient.Common.Menu;
using RebirthClient.Common.Menu.Settings;
using Patchbay.Interop;
using TMPro;
using UnityEngine;
using UnityEngine.Events;
using UnityEngine.UI;

namespace Patchbay.Internal;

/// <summary>A title with rows below it that can be scrolled: a copy of the "General" part of the settings page.</summary>
internal sealed class PageSection
{
    readonly LocalizeText title, subtitle;
    readonly List<Action> refresh = [];
    readonly string backKey;
    string? shownSubtitle;

    public PageSection(GameObject section)
    {
        Object = section;
        (title, subtitle) = (section.transform.Find("TitleSection/Title").GetComponent<LocalizeText>(), section.transform.Find("TitleSection/Subtitle").GetComponent<LocalizeText>());
        Icon = section.transform.Find("TitleSection/Icon").GetComponent<Image>();
        Group = section.GetComponentInChildren<HierarchicalNavGroup>(true);
        Layout = Group.GetComponent<FlexLayout>();
        backKey = Group._onRedKey;
    }

    public GameObject Object { get; }
    public Image Icon { get; }
    /// <summary>The rows, which are children of the same object.</summary>
    public HierarchicalNavGroup Group { get; }
    public FlexLayout Layout { get; }

    public void SetTitle(string text) => title.SetTextDirectly(text);

    public void SetSubtitle(string text)
    {
        if (text != shownSubtitle) subtitle.SetTextDirectly(shownSubtitle = text);
    }

    /// <summary>What the red button does while a row here is chosen.</summary>
    public void OnBack(Action back)
    {
        Group._onRed = new UnityEvent();
        Group.AddOnRedListenerAndKey(back, backKey);
    }

    /// <summary>Runs something now and with every <see cref="Refresh"/>, until <see cref="Clear"/>.</summary>
    public void Follow(Action update)
    {
        refresh.Add(update);
        update();
    }

    public void Refresh()
    {
        foreach (var update in refresh) update();
    }

    public void Clear()
    {
        refresh.Clear();
        for (int i = Group.transform.childCount - 1; i >= 0; i--) UnityEngine.Object.DestroyImmediate(Group.transform.GetChild(i).gameObject);
    }

    /// <summary>All rows are there now.</summary>
    public void Rebuilt()
    {
        Group.SetHierarchyDirty();
        Layout.RefreshRootLayout();
    }
}

/// <summary>Makes rows for a page out of those of the settings page. What they show is asked for again now and then.</summary>
internal sealed class PageRows
{
    const float SmallestLetters = 14, IconLeft = 12, IconGap = 14;
    /// <summary>The game's own sliders leave little room for the text beside them.</summary>
    const float SliderWidth = 420, NumberWidth = 90;

    readonly GameObject entry, section, toggle, slider, carousel, button, header, text;
    readonly Image icon;

    /// <param name="page">Where the models are kept.</param>
    /// <param name="entry">A button of the list on the left.</param>
    /// <param name="general">What is on the right. It becomes the model of all sections.</param>
    public PageRows(Transform page, GameObject entry, GameObject general)
    {
        Panel = general.transform.parent;
        var models = new GameObject("Models");
        models.SetActive(false);
        models.transform.SetParent(page, false);

        GameObject Model(Component? of)
        {
            var model = (of ?? throw new InvalidOperationException("The settings page has other rows.")).gameObject;
            model.transform.SetParent(models.transform, false);
            // They connect a row with a setting of the game. One of them needs the other.
            foreach (string kind in (string[])["SettingFieldLocalizer", "SettingField"])
                foreach (var part in model.GetComponents<MonoBehaviour>())
                    if (part.TypeName.EndsWith(kind, StringComparison.Ordinal)) UnityEngine.Object.DestroyImmediate(part);
            return model;
        }

        var content = general.GetComponentInChildren<HierarchicalNavGroup>(true).transform;
        this.entry = Model(entry.transform);
        toggle = Model(content.GetComponentInChildren<ToggleField>(true));
        slider = Model(content.GetComponentInChildren<SliderField>(true));
        carousel = Model(content.GetComponentInChildren<CarouselField>(true));
        button = Model(content.GetComponentInChildren<ButtonNavigatable>(true));
        header = Model(content.GetChild(0));
        // Texts are as high as they have to be.
        text = UnityEngine.Object.Instantiate(header, models.transform);
        text.GetComponent<FlexLayout>().Height = YGValue.Auto;
        var letters = text.GetComponent<TMP_Text>();
        letters.fontSize = toggle.GetComponentInChildren<TMP_Text>(true).fontSize;
        letters.textWrappingMode = TextWrappingModes.Normal;
        icon = general.transform.Find("TitleSection/Icon").GetComponent<Image>();
        section = general;
        section.transform.SetParent(models.transform, false);
        for (int i = content.childCount - 1; i >= 0; i--) UnityEngine.Object.DestroyImmediate(content.GetChild(i).gameObject);
    }

    /// <summary>The right side of the page.</summary>
    public Transform Panel { get; }

    public PageSection NewSection(Transform parent, string name)
    {
        var copy = UnityEngine.Object.Instantiate(section, parent);
        copy.name = name;
        copy.SetActive(true);
        return new PageSection(copy);
    }

    static GameObject Add(PageSection to, GameObject model, Func<string> label, bool canShrink = true)
    {
        var row = UnityEngine.Object.Instantiate(model, to.Group.transform);
        var place = row.GetComponentInChildren<LocalizeText>(true);
        if (canShrink)
        {
            var letters = place.GetComponent<TMP_Text>();
            (letters.fontSizeMax, letters.fontSizeMin, letters.enableAutoSizing) = (letters.fontSize, SmallestLetters, true);
        }
        string? shown = null;
        to.Follow(() =>
        {
            if (label() is var now && now != shown) place.SetTextDirectly(shown = now);
        });
        return row;
    }

    static void Lock(PageSection section, Navigatable row, Func<bool> isLocked) => section.Follow(() =>
    {
        if (row.Locked != isLocked()) row.SetLocked(isLocked());
    });

    public GameObject AddEntry(PageSection to, Func<string> label, Action press, Action select)
    {
        var row = Add(to, entry, label);
        var button = row.GetComponent<ButtonNavigatable>();
        (button._onSubmit, button._onSelected) = (new Button.ButtonClickedEvent(), new UnityEvent());
        button.AddOnSubmitListener(press);
        button.AddOnSelectedListener(select);
        return row;
    }

    /// <summary>At the left end of an entry.</summary>
    public Image AddIcon(GameObject row, float size)
    {
        row.GetComponent<FlexLayout>().PaddingLeft = IconLeft + size + IconGap;
        var image = UnityEngine.Object.Instantiate(icon, row.transform);
        var place = image.rectTransform;
        place.anchorMin = place.anchorMax = place.pivot = new Vector2(0, 0.5f);
        (place.anchoredPosition, place.sizeDelta) = (new Vector2(IconLeft, 0), new Vector2(size, size));
        return image;
    }

    public void AddHeader(PageSection to, string words) => Add(to, header, () => words);

    public void AddText(PageSection to, Func<string> words) => Add(to, text, words, canShrink: false);

    public void AddButton(PageSection to, Func<string> label, Action press, Func<bool>? isLocked = null)
    {
        var row = Add(to, button, label).GetComponent<ButtonNavigatable>();
        (row._onSubmit, row._onSelected) = (new Button.ButtonClickedEvent(), new UnityEvent());
        row.AddOnSubmitListener(press);
        if (isLocked is not null) Lock(to, row, isLocked);
    }

    public void AddToggle(PageSection to, Func<string> label, Func<bool> value, Func<bool> isLocked, Action<bool> set)
    {
        var row = Add(to, toggle, label).GetComponent<ToggleField>();
        row._onValueChanged = new UnityEvent_1<bool>();
        row.Initialize(value(), (Action<bool>)(on =>
        {
            if (on != value()) set(on);
        }));
        to.Follow(() =>
        {
            if (row.Value != value()) row.SetValueWithoutNotify(value());
        });
        Lock(to, row, isLocked);
    }

    public void AddCarousel(PageSection to, Func<string> label, string[] choices, Func<int> value, Func<bool> isLocked, Action<int> set)
    {
        var row = Add(to, carousel, label).GetComponent<CarouselField>();
        (row._onValueChanged, row._disableLocalization) = (new UnityEvent_1<int>(), true);
        // A value without a name looks like the first one.
        int Place() => Math.Max(0, value());
        row.Initialize(Place(), new Il2CppArray<string>(choices).Cast<Il2CppSystem.Collections.Generic.IReadOnlyList_1<string>>(), "");
        row.AddListener((Action<int>)(index =>
        {
            if (index != value()) set(index);
        }));
        to.Follow(() =>
        {
            if (row.Value != Place()) row.SetValueWithoutNotify(Place());
        });
        Lock(to, row, isLocked);
    }

    public void AddSlider(PageSection to, Func<string> label, (double Min, double Max, double Step, int Digits) scale, Func<double> value, Func<bool> isLocked, Action<double> set)
    {
        var row = Add(to, slider, label).GetComponent<SliderField>();
        if (row.transform.Find("Slider Container") is { } container && container != null)
        {
            container.GetComponent<FlexLayout>().Width = SliderWidth + NumberWidth;
            if (container.Find("Slider") is { } bar && bar != null && bar.GetComponent<FlexLayout>() is { } size && size != null) size.Width = SliderWidth;
        }
        row._onValueChanged = new UnityEvent_1<double>();
        double Rounded(double number) => Math.Round(number, scale.Digits);
        row.Initialize(value(), (Action<double>)(number =>
        {
            if (Rounded(number) != Rounded(value())) set(number);
        }), scale.Min, scale.Max, scale.Step, scale.Digits, false, "", false);
        double shown = double.NaN, place = double.NaN;
        to.Follow(() =>
        {
            double now = value();
            if (now == shown && row.Value == place) return;
            row.SetValueWithoutNotify(now);
            (shown, place) = (now, row.Value);
            // The bar only knows its steps, but the file of the settings may have a value between them.
            if (Rounded(place) != Rounded(now)) row._valueText.text = now.ToString(CultureInfo.InvariantCulture);
        });
        Lock(to, row, isLocked);
    }
}
