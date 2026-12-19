Vendored iced_term 0.8.0 (MIT, https://github.com/Harzu/iced_term).
Change: `hex_to_color` in src/theme.rs also accepts `#RRGGBBAA`, so the
terminal background can be see-through (frosted glass in advina).
Also: view.rs is_app_shortcut keeps tab/zoom/new-window keys for the app.
Also: inverse/selected text drawn in the background colour is made solid (fg.a = 1).
Also: the view state is reset when another terminal (tab) takes the same widget slot.
