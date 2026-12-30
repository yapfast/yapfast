This is smithay-clipboard 0.7.3 from crates.io, under its MIT license.
Iced's Wayland clipboard already uses it through window_clipboard.

Yapfast installs a handler for `text/uri-list` drops on the clipboard
worker. On Hyprland, clipboard offers go to the client's first Wayland
data device, so clipboard and drag and drop share the seat device.
The worker reads dropped URI lists asynchronously. It retains an
offer the pointer left until the next drag enters because Weston can cancel a drag
whose last offer is destroyed before the next destination gets one.
