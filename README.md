<p align="center">
  <img src="https://raw.githubusercontent.com/onethree7/patrician-build_anywhere/main/assets/build-anywhere-cover.png" alt="Patrician III Build Anywhere" width="360">
</p>

<h1 align="center">Build Anywhere</h1>
<h1 align="center">Destroy Everything</h1>

<p align="center"><b>Build where you shouldn't. Tear down what isn't yours.</b><br>
A Patrician III mod · 0.2.0-beta · slowly maintained, mostly for fun</p>

---

## What you can break

- **Build on any clear ground.** Green building site? Optional. Workshops in the meadow, houses in odd corners, wells wherever you like.
- **Wipe competitor buildings off the map.** Their workshop is in your way? Not for long.
- **Wipe city buildings off the map.** Yes, finally. The city's houses and businesses get the same demolish button as yours.
- **Plan your town badly, at scale.** Nobody stops you. That's the point.

## Guaranteed side effects

Something unexpected **will** happen. The game was never designed for players flattening the mayor's housing estate, and it has opinions about that. Expect odd citizens, odd statistics and odd moods.

**Save first. Demolition cannot be undone.**

## What still stops you

- Money, materials and the game's usual building checks still apply. The mod finds you the ground, not the gold.
- Fisheries still need water next door. Roads, walls, towers and gates follow the game's own rules.
- Buildings that are in use can't be demolished. To remove city buildings in a town, you need a presence there (an office, for example).
- Churches and other buildings with their own menu are safe from you. For now.

## Install

1. Get [**patrician-build_anywhere-0.2.0-beta.zip**](https://github.com/onethree7/patrician-build_anywhere/releases) and extract it into the game folder, so you end up with `mods\build_anywhere.dll`.
2. Start the game with `Patrician3_modloader.exe` (P3Modding modloader).

To uninstall, delete `mods\build_anywhere.dll`.

## Compatibility

Tested on the Patrician III development test installation with the P3Modding modloader. If your executable doesn't match, the mod logs an error at startup and leaves the game alone.

## Broke something interesting?

Open an [issue](https://github.com/onethree7/patrician-build_anywhere/issues) with your Patrician3.exe version or SHA-256, the town, the building and its owner, and what happened. Screenshots are welcome; only attach saves you're happy to share publicly.

<details>
<summary>For developers</summary>

Needs Rust with the `i686-pc-windows-msvc` target.

    rustup target add i686-pc-windows-msvc
    cargo test --locked --target i686-pc-windows-msvc
    cargo build --locked --release --target i686-pc-windows-msvc

`powershell -File tools\package.ps1` builds the release ZIP into `dist\`. Building IDs follow the P3Modding [building reference](https://p3modding.github.io/basics/buildings.html).

</details>

## License

Apache License 2.0. No Patrician III game files or artwork are included.
