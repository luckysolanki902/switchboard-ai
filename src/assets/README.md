# Profile artwork

The Claude mark comes from [Simple Icons](https://simpleicons.org/) under SIMPLE-ICONS-LICENSE.md. The OpenAI Blossom comes from [OpenAI's official brand assets](https://openai.com/brand/). The normalized SVGs retain those paths with a tighter viewBox. Native shortcuts use generated alpha masks for these two monochrome templates.

The editor artwork comes from the supplied files, preserved byte for byte.

- `Google-Antigravity-Icon-White.svg` is the supplied white Antigravity logo for colored profiles. Its SHA-256 digest is `3c56bf027c6278db6dea6755b656fb1e0b76f59220d99c697d3d0e137b2600ce`.
- `antigravity-google-logo.png` is the transparent 256 × 256 Antigravity mark. Its SHA-256 digest is `efbca6922911f5867effc62a6625306d1c344c29fdee97c5bc431253c4894eeb`.
- `CUBE_2D_LIGHT.svg` and `CUBE_2D_DARK.svg` are the flat cubes for light and dark surfaces from the [Cursor brand kit](https://cursor.com/brand). The SHA-256 digests are `c483c02f78eb2619778fdd959e72a9adfac4844854472cd2653d4cbfd60e4d71` and `cd0e3e5d8991a4cdd4577f8896cd063105207665165c73e25a1ff918dd367eb7`, respectively.
- `CUBE_25D.svg` is the shaded variant for static shortcut icons. Its SHA-256 digest is `b988bb319a68358fd4ba751ab3813e82c8bb04e6c2f2ed913889a9b621471b14`. Switchboard shows the [updated Cursor app](https://docs.grok.com/build/agents-window/enterprise/endpoint-security) as Grok Build.

All four apps place a monochrome mark on the selected profile color. The workspace and native icons use the white Antigravity shape and the 2D Cursor cube as masks. The app picker and uncustomized entries retain the original transparent artwork. New shortcuts use the current profile colors. Existing shortcuts keep their saved artwork.

Run `node scripts/generate-brand-assets.cjs` from the repository root to reproduce the native assets. The vendor marks belong to their owners and do not imply affiliation or endorsement. Review each owner's distribution guidelines before publishing.
