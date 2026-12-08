# Artwork, audio and typeface notices

## The icon and the opening

The icon of Clavilux and its opening are drawn by Clavilux's own code, and are under the MIT
license of the repository like the rest of it. A clavilux was Thomas Wilfred's light organ of the
1920s, which played colored light; both show a beam of white light that a prism of glass opens
into a fan of the spectrum, on deep indigo.

- The icon is drawn by `scripts/draw-icon.mjs`, with nothing but Node: every build draws it into
  the ignored `public/` (`npm run dev` and `npm run build` run `scripts/prepare-assets.mjs`),
  as `clavilux-icon.png` and in each size in `public/icons/`, the small ones drawn at their own
  size. `electron/create-icon.ps1` and `electron/create-icon.sh` put those sizes into the icon
  files of Windows and macOS. The repository keeps no picture of it, only the same mark as an SVG,
  `docs/assets/clavilux-icon.svg`, for the pages that show the project; `npm run assets:svg`
  writes it again.
- The opening is drawn on a canvas as it plays (`src/app/opening-scene.ts`); no film is made or
  shipped.
- The pets that come with the application are drawn the same way, by `scripts/draw-pets.mjs`.

## Local background music

No music comes with this project. Settings can import an audio file that the user
has, and the application also looks for one optional file in the application data of
the device. Either stays on that device: it is excluded from Git, and building a
package does not copy it. A recording that a user plays this way belongs to its
rights holders, and nothing here grants a right to it. Users may mute, replace or
remove their local music.

## Typefaces

The interface is set in two typefaces, which the build takes from their Fontsource
packages and ships inside the application. Both are under the SIL Open Font License,
Version 1.1, whose full text follows the table. This notice is shipped with the
application as `ASSET-NOTICES.txt`, beside the fonts.

| Typeface | Package | Copyright |
| --- | --- | --- |
| Figtree, for the words of the interface | `@fontsource-variable/figtree` | Copyright 2022 The Figtree Project Authors (https://github.com/erikdkennedy/figtree) |
| JetBrains Mono, for code and paths | `@fontsource-variable/jetbrains-mono` | Copyright 2020 The JetBrains Mono Project Authors (https://github.com/JetBrains/JetBrainsMono) |

Chinese and Japanese are drawn in the faces of the system, which are not shipped.

```text
-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
```
