# Sesame vault preview

This preview shows Sesame's screens on Lattice with made-up accounts.

The [native desktop package](apps/sesame/README.md) contains the screens, sample data and vault adapters. The [platform guide](PLATFORMS.md#run-the-sesame-preview-on-windows-or-macos) covers startup on Windows and macOS. It depends on Lattice. Run `cargo test --locked -p latticeui` to test the framework alone.

Set `SESAME_UI` to a local desktop checkout with the opening screen and vault grid styles in `src/app.css`, `design/tokens.css` and the matching fonts in `design/fonts`. The native example builds its own controls and uses fictional accounts. Run one scene at a time from the Lattice root.

```sh
export SESAME_UI=/path/to/sesame-desktop
cargo run --locked --release --example sesame_preview -- light grid 1260x772
cargo run --locked --release --example sesame_preview -- dark long-grid 1260x772
cargo run --locked --release --example sesame_preview -- dark locked 1260x772
cargo run --locked --release --example sesame_preview -- light long-grid 1280x800 10000
```

The small grid has 14 accounts. Search for `google` and choose Work to distinguish the two accounts. The long grid has 2,000 accounts. Try `northwind`, then change the sort order or switch to List view. The window uses one column at 960 CSS pixels or narrower and remembers your wide layout.

Press `/` or `Ctrl+K` outside a text field to search the whole vault from any unlocked page. In the vault, `Ctrl+F` keeps your filters. On a Mac use Command in place of Ctrl. Press Down to focus the first match, then use the arrows, Home or End. Enter opens the focused account and Escape returns to it. You can also start in `list`, `long-list`, `search`, `empty`, `detail` or `long-detail`. With no scene the preview starts locked. Use only fictional input.

Recently viewed items appear above the open item. Locking clears this history.

Choose Add or open an account and choose the pencil to edit it. A blank password on an edit keeps the old password. The preview saves fictional changes in memory. Enter an invalid website such as `file:///example` to try a failed save. Cancel or press Escape to discard changes or keep editing.

Right-click a card or list row, hold it, or focus it and press Menu or Shift+F10. Choose Open details, toggle the star or select Move to folder. Right opens the folder choices. Left or Escape goes back and Escape closes the menu. Changes stay in memory. Clipboard commands remain in the detail view.

The optional final argument for `long-grid` and `long-list` accepts `100`, `2000` or `10000`. Set `LATTICE_PREVIEW_LARGE_TEXT=1` for a 20 pixel root font or `LATTICE_PREVIEW_REDUCED_MOTION=1` to reduce motion.

Choose Select and click a card, then Shift-click another card or use Shift with the arrows. The count includes hidden selections. Select all or Ctrl+A replaces them with every match, including unmounted accounts. Repeat to clear. In a text field Ctrl+A selects text. Favourite, Move, Tag and Delete act on the counted accounts. Move and Tag require submission and Delete requires confirmation. Escape closes the destination menu first, then the editor, then selection. A completed action focuses the last focused account if it still matches, otherwise the search field.

Press `Ctrl+L` to lock and `Ctrl+T` to switch themes. Try the sidebar, the collection buttons, the grid and list switch, or General and Data in Settings. Their highlights follow the selected button. Keyboard navigation shows a focus outline. The opening scene and highlights respect reduced motion.
