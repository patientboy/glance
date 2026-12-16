# WI-002 Request

Date: 2026-12-15

## The owner's words

After being asked whether to switch to the Genome palette (black and white plus one orange-red
accent instead of Glance's current blue):

> Yes, warn, yes switch to the genome pallets but add additional colors that work with the
> palette since it is only three colors today. Update the icons.

("Warn" is WI-001.)

Asked which icons, the owner chose **both**: a new app icon in the Genome style (taskbar, dock,
installer, phone home screen), and the in-app icons redrawn in one consistent line style
(Lucide-like, as Genome uses).

## Context

The Genome reference (tokens only; no licence file, so no assets or code are copied) and a
proposed token mapping are in `docs/design/ux-guide.md`. WI-001 added `--warn` / `--warn-tint`,
which must stay distinct from Genome's orange-red signal colour and from `--err`. Backlog UX-01;
the UX review of WI-001 proposed UX-06 (focus ring on every control, reduced motion, announced
toasts, Dark primary-button text contrast) to fold in here.

## Owner checkpoint (2026-12-15)

- App icon: the screen with a stand, but the owner noted the centred red dot "looks a little bit
  like Hal from 2001 a space odyssey". Shown three alternatives, chose **B. Corner light**: a
  small signal dot in the lower-right corner of the screen, no centred dot.
- Light `--err`: the deeper red (`#c30839`, UX-1) rather than Genome's `#e7000b`.
- Linux: accept the generated Linux icon as untested; a Linux CI build is separate backlog work.
- Go-ahead: build it as reviewed (UX-1 to UX-5, SEC-1 to SEC-4).
