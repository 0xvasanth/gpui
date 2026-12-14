gpui: When replaying a shortcut moves focus, GPUI matches the current key
against the new focus without carrying over the previous chord or its timeout.
Standalone modifier presses no longer trigger shortcuts across focus changes.
