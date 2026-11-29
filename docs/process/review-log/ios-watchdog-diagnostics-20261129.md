# iOS watchdog diagnostics

Starting commit `b1119132ead86e5cc0d71ac12345104f55dbeee5`.

iOS stopped Meguri after a screen update exceeded the watchdog's 10-second limit. The main thread was processing layout at termination. The report identifies where it stopped, and the event that started the slowdown is unknown.

The iOS unified log category `UITransitions` records the last observed scene phase, size classes, root section, and compact layout orientation. Messages contain only enum values. On a connected device, collect a local log archive with `log collect` and filter for subsystem `com.antoinefink.meguri` and category `UITransitions`. Compare the events to the crash timestamp. Device log collection requires an administrator account. Availability depends on iOS log retention.

The implementation ran in session `s-20261129T213209Z-6dcbcadd`. Independent review in session `s-20261129T213459Z-07c3ae07` found that an unfolded Duo can switch its layout while both size classes stay regular. Fixer session `s-20261129T213802Z-f51176ff` added an event from the shell's existing tall-or-wide layout state. The source re-review ran in session `s-20261129T214038Z-7833d42d`.
