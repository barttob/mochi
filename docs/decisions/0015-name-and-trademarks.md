# 0015: Name, domains and trademarks

**Status:** Checked; keeping "Mochi Shell" for the alpha, with one trademark to settle before 1.0.
**Date:** 2026-12-17

## What was checked

On 2026-12-17: domain registries over RDAP, the US register through Trademarkia and Justia, the EU and international
registers through TMview (classes 9 and 42, offices EUIPO, Poland and WIPO), WIPO's Madrid Monitor, and a web
search for software called Mochi. This is a search, not legal advice; the registers' own sites are the record.

## Domains

| Domain | Registry answer |
| --- | --- |
| mochishell.com | not registered (Verisign RDAP 404; `mochi.com` answers 200 as a control) |
| mochishell.app, mochishell.dev | not registered (Google Registry RDAP 404; `mochi.app` answers 200) |
| mochishell.org | not registered (PIR RDAP 404) |
| mochi-shell.com | not registered |
| getmochi.com | registered by someone else |

`github.com/barttob/mochi`, which the update feed, crash reports and README point to, answered 404 to an
unauthenticated request: it is private or not created yet. It must be public before the first release, or updates
and crash report links fail.

## Trademarks for MOCHI in software

| Mark | Owner | Classes | Where | Status | Goods |
| --- | --- | --- | --- | --- | --- |
| MOCHI, IR 1643005 | Univers Pte. Ltd. (Singapore; was Envision Digital) | 9 | Madrid: AU, BR, CA, **EU**, GB, ID, IN, JE, JP, KR, MA, MX, MY, TH, TN, US, VN | Active to 2031-11-30; its US part (79332884) was abandoned in 2024 and its Australian part invalidated in 2026 | Robot and robotics software, RPA software, **application software**, **mobile operating systems**, robot operating systems, chargers, vehicle location |
| MOCHI, US 99000425 | Genmo, Inc. | 9, 41, 42 | US | Pending, notice of allowance issued (status 2026-10-20) | AI software for creating visual media (Genmo's Mochi video model) |
| MOCHI, US 86534978 / EUTM 014444897 | Marvell | 9, 42 | US, EU | Cancelled / expired | Chips and their software |
| MOCHI HEALTH | Mochi Health Corp. | | US | Pending | Health services |

Other marks containing the word in class 9 (Soy & Mochi, emochi, MochiChat, MOCHIES, mochimeow, Mochi a girl) are
different marks for unrelated goods.

Software already called Mochi: Mochi Cards (flashcards, Windows app; it owns `%LOCALAPPDATA%\Mochi`, which is why
Mochi Shell uses `MochiShell` folders), Genmo's Mochi video model, the Mochi programming language, and several
small GitHub projects (terminals, coding agents).

## Decision

- Use the full name **Mochi Shell** wherever the product is named: the README, the setup window, the Settings → Apps
  entry and the Start menu shortcut already do. `mochi` stays the program and command name, and parts keep their
  own names (Mochi Tune).
- Keep the name for the alpha. The one live conflict worth settling is Univers' IR 1643005: a word mark MOCHI in
  class 9 that covers the EU and lists "application software" and "mobile operating systems". Its use is robotics
  and electric-vehicle charging, a different market from a desktop shell, and "Mochi Shell" differs from "MOCHI",
  but the goods as written are broad. Before 1.0 (or before registering a mark), have a trademark lawyer look at it;
  if they advise against the name, rename then, while few people have installed it.
- Register `mochishell.com` (and `mochishell.app` if wanted) before announcing the alpha, so nobody takes them first.

## Turned down

- **Renaming now.** No owner of a live mark sells desktop shells, the search found nobody using "Mochi Shell", and
  a rename before a lawyer's view would be a guess.
- **Registering a trademark now.** It costs money and time before anyone uses Mochi; revisit with the lawyer's view.
