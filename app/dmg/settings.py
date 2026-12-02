# dmgbuild settings for the release disk image (scripts/bundle-app passes -D app=… -D background=… -D icon=…).
# Finder opens the window at 660 × 400 points with the app on the left and an Applications link on
# the right; app/dmg/background.tiff (rendered by app/examples/dmg-background.rs) draws the arrow.
import os

app = defines["app"]
app_name = os.path.basename(app)

files = [app]
symlinks = {"Applications": "/Applications"}
icon_locations = {app_name: (170, 190), "Applications": (490, 190)}
background = defines["background"]
icon = defines.get("icon")

format = "ULFO"
filesystem = "APFS"
window_rect = ((200, 160), (660, 400))
default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
arrange_by = None
icon_size = 128
text_size = 13