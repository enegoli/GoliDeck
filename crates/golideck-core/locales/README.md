# Languages

English and Japanese stand side by side in the source, in calls such as
`tr("Add", "追加")` and `trf!("{n} items", "{n} 件", n = count)`. Every other language is one
file in this folder:

| File | Language |
| --- | --- |
| `zh-CN.toml` | Simplified Chinese (简体中文) |
| `ko.toml` | Korean (한국어) |
| `tr.toml` | Turkish (Türkçe) |

A file has three tables:

- `[text]`: the English text of the source and its translation. A text that is missing is
  shown in English.
- `[search]`: more words that find a row of the settings, by the English name of the row.
- `[icons]`: words for the search of the icon library, and the English word it knows.

## Changing a translation

Edit the text on the right of `=`. Keep the `{names}`, which are replaced by values, and the
line breaks (`\n`). The order may change: `"{month} {day}" = "{day} {month}"`.

After a text of the source was added or changed, this test lists what each file lacks and
what it no longer needs:

```
cargo test -p golideck-core --test translations
```

## Adding a language

1. Copy a file of this folder to `<code>.toml` and translate it. The test above lists the
   Japanese text next to each missing English one if you start with an empty `[text]`.
2. In `crates/golideck-core/src/i18n.rs`, add the language to `Lang` and to `LANGUAGES`
   (code, own name, locale, font of the dock, catalog), and its Windows language to
   `Lang::from_windows`.
3. In `src/ipc.rs`, add the title of the settings window to `title_in`. The compiler asks
   for it. In `src/settings/ui/theme.rs`, check the fonts of the settings window.
4. In `installer/golideck.iss`, add the language to `[Languages]`, its `[CustomMessages]` and
   the same window title to `SettingsTitle`. Inno Setup has no Simplified Chinese; its
   texts are in `installer/languages`.
5. Run `cargo test --workspace`, and look at the dock, its panels and every tab of the
   settings in the new language. Long words matter most in the panels and in the tiles of
   the widgets.
