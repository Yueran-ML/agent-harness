"""Feishu: a personal assistant that the user talks to in Feishu, or in Lark.

The user makes an app of their own in the developer console of Feishu, gives it a bot, and
hands Clavilux its App ID and App Secret. Clavilux then keeps a long connection to Feishu
from this machine, hears what the user writes to the bot, and answers there with an agent of
its own.

What there is:

- :mod:`clavilux.feishu.app` names the two platforms, and where their APIs are.
- :mod:`clavilux.feishu.store` keeps the app, its App Secret, and how the assistant is doing.
- :mod:`clavilux.feishu.client` asks the REST API in the name of the app.
- :mod:`clavilux.feishu.frames` writes and reads the frames of the long connection.
- :mod:`clavilux.feishu.link` keeps the long connection, and hears the events of the app.
- :mod:`clavilux.feishu.messages` reads what a message says, and writes an answer as messages.
- :mod:`clavilux.feishu.documents` is the tool with which the agent reads documents of Feishu.
- :mod:`clavilux.feishu.words` holds what the assistant says by itself, in Chinese and English.
- :mod:`clavilux.feishu.bot` is the assistant: the frontend of ``clavilux feishu``.
- :mod:`clavilux.feishu.setup` sets the app up, says how the assistant is doing, and forgets it.
"""
