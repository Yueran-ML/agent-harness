# Pictures

## The demo

`demo.gif` shows Clavilux at a terminal. No model was asked for it. The replies are those
of a real run of `deepseek-flash`, which is kept in `tests/fixtures/recorded/deepseek-fix`,
and they come again a few letters at a time. Everything else is the program as it is
shipped: the terminal interface, the question before the command, and the tools, which ran
for real in a copy of the working directory of that run. A script typed the task of the run
and answered the question.

The demo was recorded with version 0.3.0, which stands in its first line.

The frames were drawn from what the terminal was sent, at 110 columns and 30 rows, by a
program that is not in this repository. The demo is one of the documents of the project,
and the MIT license covers it.

## The studio

`studio-tour.gif` shows the editing studio of the desktop application, version 0.2.0, going
through the Media, Edit, Color, Fairlight and Deliver pages. It was recorded from the screen,
because the viewers are drawn by the engine in windows of their own, which a capture of the
page alone leaves black. A script switched the pages, started and stopped playback and dragged
the Offset and Gain wheels; the frames where a viewer was still moving to its new place were
left out.

The four clips of the timeline are stock footage from [Pexels](https://www.pexels.com), used
under the [Pexels License](https://www.pexels.com/license/). The footage is not covered by the
MIT license, and its authors and Pexels do not endorse Clavilux. The sound on the timeline was
generated for the recording.

## The icon

`clavilux-icon.svg` is the icon of the application: a prism of glass on black, which turns a
beam of white light into its colours. It is drawn by `desktop/scripts/draw-icon.mjs`, which
makes the icons of the systems from the same drawing (`npm run assets:svg` writes this file
again), and the MIT license covers it as it covers the code.
