# Icon Composer layer (macOS 26 icon that follows Dark, Tinted and Clear)

`check.svg` is the flat check mark. Icon Composer adds the glass, the shine
and the tinted and clear versions itself.

1. Open Icon Composer (it comes with Xcode 26).
2. Drag `check.svg` onto the canvas.
3. Set the background (Fill) to black, or a dark gradient.
4. Save as `AppIcon.icon` in `app/src-tauri/icons/`.
5. In `app/src-tauri/tauri.conf.json`, add `"icons/AppIcon.icon"` to `bundle.icon`.
   Keep `icons/icon.icns`: older macOS versions use it.
6. Build with `npm run build` (Tauri CLI 2.11 or newer runs `actool` for you).
