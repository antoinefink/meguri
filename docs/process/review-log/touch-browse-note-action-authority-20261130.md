# Touch Browse note commands

Starting commit `1475aaf87301a4fde2aa9459bad1a792aa845f8b`.
Scope is `browser/workspace` V14.3 and V8.2 and
`browser/bulk-framework` K1.

Previous and Next can move the selection before the inspector shows the
selected note. The More menu now captures the result target that belongs
to the displayed note and card. Each note command checks that capture
again when invoked. Undo stays available while a new note opens.

The command waits for a reused field editor to open the new note. The
touch preview covers a previous card until the current card renders and
keeps the native view mounted. The existing preview retry stays available.

On the old row-index route, a control in a synthetic collection deleted
the second note while the first note remained visible and stored
(`swift-test/20261130T180847Z-21137`). Disabling only the editor-start
check also admitted the second note while the borrowed page showed the
first (`swift-test/20261130T181424Z-28752`). The restored model passed
39 focused tests (`swift-test/20261130T181244Z-25790`). The real Core test
checks that the held actions write nothing, and that a fresh action
removes only the second note and Undo restores it. The native regression
checks the preview and Card Info before and after Next on iPhone.

The filtered implementation used session `s-20261130T175748Z-187d41b2`.
The final export is `cleanroom/20261130T182103Z-33343`. The separate
complete-content review classified the patch and session as public.
The verified patch SHA-256 is
`11c7d7ecc59449062ab40d851d452c85329450351124f968c43afa8d484c63c5`.
The session record SHA-256 is
`5a125be299486c5dc1511d92ab6b92fc7d24bf8644c67452e10168ec598a4f21`.
