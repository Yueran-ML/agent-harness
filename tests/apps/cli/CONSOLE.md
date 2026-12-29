# Console release smoke test

Use a temporary project and an isolated CLAVILUX_HOME on Windows Terminal, a native Windows console, and a POSIX terminal. Use a scripted provider with a delayed response and a harmless command that requires approval. Keep all network keys unset. Run clavilux chat with that profile.

1. Paste a multiline block with bracketed paste enabled. Confirm the draft is intact and no turn begins before Enter.
2. Send the draft, then press Escape while the reply is pending. Confirm one stop and a responsive prompt.
3. Press Ctrl+C with a draft and again while a response is pending. Confirm no text is submitted and that the prompt recovers.
4. Close the terminal during approval. Confirm the operation never runs and the session opens in a second instance.
5. Enter /exit and record exit status 0. Check cursor visibility, terminal echo and bracketed paste after return to the shell.

Record OS, terminal, keyboard layout, result and any reproduction notes in the release evidence.
