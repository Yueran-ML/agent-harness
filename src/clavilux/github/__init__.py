"""GitHub: signing in with the device flow of a GitHub App, and asking GitHub in that name.

Clavilux keeps no accounts of its own. A user who signs in to GitHub lets Clavilux reach
the repositories that the user chose for its app, in the name of the user.

What there is:

- :mod:`clavilux.github.app` names the GitHub App and where GitHub is.
- :mod:`clavilux.github.store` keeps the tokens, apart from the keys of models.
- :mod:`clavilux.github.oauth` gets the tokens with the device flow, and renews them.
- :mod:`clavilux.github.session` hands out a token for the API that holds.
- :mod:`clavilux.github.client` asks the REST API of GitHub with it.
- :mod:`clavilux.github.signing` says who signed in, keeps the sign-in with the picture of
  the user, and lists what Clavilux may reach.
- :mod:`clavilux.github.tools` is the plugin of the tools with which the agent reads there
  and, after it asked, writes there.
- :mod:`clavilux.github.git` runs git for those tools, with the token for one run.
"""
