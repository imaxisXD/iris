# The layout of the Mac download's window, for dmgbuild (scripts/build-dmg.sh runs it).
# It writes Finder's own layout file, so no Finder window opens while building.
import os.path

app = defines["app"]

format = "ULMO"  # smallest; needs macOS 10.15, and Iris needs 15
files = [app]
symlinks = {"Applications": "/Applications"}
icon = defines["icon"]
background = defines["background"]

# The window: 660 × 495 points of picture under Finder's title bar.
window_rect = ((300, 220), (660, 495 + 32))
default_view = "icon-view"
show_status_bar = show_tab_view = show_toolbar = show_pathbar = show_sidebar = False
arrange_by = None
icon_size = 112
text_size = 13
icon_locations = {os.path.basename(app): (155, 290), "Applications": (509, 290)}
