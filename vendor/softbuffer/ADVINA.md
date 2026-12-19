# softbuffer 0.4.6, patched for advina

`src/backends/wayland/buffer.rs`: buffers are Argb8888 instead of
Xrgb8888, so windows drawn on the CPU (tiny-skia) keep their transparency
(the terminal's glass). tiny-skia writes premultiplied alpha in the top
byte, which is what Argb8888 expects.
