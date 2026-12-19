# iced_tiny_skia 0.14.0, patched for advina

`src/window/compositor.rs`: the buffer age is ignored and every frame is
drawn whole. With partial redraws, transparent layer-shell popups (the
quick panel, the Wi-Fi window) showed black or stale areas outside the
part that changed. Popups are small, so full redraws cost little.
