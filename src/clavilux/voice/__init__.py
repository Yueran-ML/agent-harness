"""The voice of Clavilux: speech made by Breeze TTS 2, on the user's own graphics card.

Nothing of Breeze comes with Clavilux. At the user's request it is installed into WSL on Windows,
or onto Linux itself (:mod:`clavilux.voice.install`); its server is started when it is used and
stops by itself after some idle minutes (:mod:`clavilux.voice.launcher`). A server that the user
runs may be named instead. ``clavilux voice`` (:mod:`clavilux.apps.voice_command`), which the
desktop runs, and the agent's tool ``video_voiceover`` (:mod:`clavilux.video.voice_tools`) both
go through :class:`clavilux.voice.service.Voice`.

The weights of Breeze are for research and non-commercial use only, and so is what is made with
them. A voice cloned from a recording of a person is confirmed every time it is used.
"""
