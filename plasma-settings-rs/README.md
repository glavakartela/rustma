# plasma-settings (Rust)

Rust + Slint port of KDE **Plasma Settings** for the Rust Plasma Mobile shell. It is a
separate package: the shell itself does not depend on it.

* Same category tree as Plasma Settings (`data/categories/*.desktop`, embedded at build time).
* KCMs are discovered by reading the metadata Qt embeds in the plugin files
  (`/usr/lib/qt6/plugins/{kcms,plasma/kcms,plasma/kcms/systemsettings}`), so no Qt/KDE
  development libraries are needed. Names, descriptions and search keywords follow the
  current locale. Filtering by form factor and Qt platform works like the original.
* Opening a module starts `kcmshell6 <id>` (falls back to `systemsettings <id>`).
* A native page, **Shell & display**, edits `~/.config/plasmamobilerc` for the shell:
  default homescreen, status bar height, icon quality per area, icon softness.
  The shell reads these at start-up.

```
cargo run --release              # window
plasma-settings --list           # list modules   (-x all|handset|tablet|desktop)
plasma-settings -m kcm_kscreen   # open one module directly
plasma-settings --dump-plugins   # raw metadata, for debugging
./install.sh                     # PREFIX=/usr ./install.sh for a system install
```

Default form factor is `handset`; change with `-x` or `FormFactor=` under `[Settings]`
in `plasmamobilerc`.

Not ported: KCMs are not embedded in the window (they open as their own windows, as in
`kcmshell6`), and `KCModuleData::isRelevant()` filtering needs Qt, so modules that
Plasma Settings would hide on hardware that lacks them may still appear.
