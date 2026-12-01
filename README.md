# Patrician III Build Anywhere

Version 0.2.0-beta · Work in progress · Slowly maintained & Fun release.

<p align="center">
  <img src="https://raw.githubusercontent.com/onethree7/patrician-build_anywhere/main/assets/build-anywhere-cover.png" alt="Patrician III Build Anywhere 0.1.0-beta release cover" width="360">
</p>

Build eligible buildings on suitable open ground, including places the game does not mark as a green building site, and demolish buildings owned by the city or by competitors. This is an early beta. Please report problems through GitHub Issues; maintenance is slow, so include enough detail to reproduce the issue.

## What it changes

The mod lets supported buildings use clear, unmarked town ground while keeping their terrain requirements:

- Production businesses, houses, warehouses, wells and civic buildings require dry land.
- Fisheries require a clear land footprint next to water.
- Roads and wall-mounted actions such as towers, gates and ports keep the game's own road and wall rules.
- The game's normal checks still handle ownership, materials, money and other construction requirements.

The green building-site overlay stays as it is. On a clear unmarked site that the mod accepts, the building preview turns light. A light preview means the location is valid for terrain and footprint; the game can still reject construction for its normal cost, material or ownership checks.

Building operation IDs follow the P3Modding [building reference](https://p3modding.github.io/basics/buildings.html).

## Demolition

Buildings owned by the city or by competitors get the game's own demolish button, in the same place it appears on your own buildings. Clicking it opens the normal "Möchtet Ihr dieses Gebäude wirklich abreißen?" confirmation, and the game removes the building with its usual cleanup. The game still decides when the button is enabled, so its existing restrictions, such as buildings that are currently in use, still apply.

This covers houses, production businesses and other buildings that use the standard building information panel. Buildings with their own interaction menu, such as the church, do not get a demolish button. Removing a city-owned building requires you to have a presence in that town, for example an office.

Demolition cannot be undone. Save before trying it on a game you care about.

## Compatibility

This beta was runtime-tested with the Patrician III development test installation and the P3Modding modloader. Other game editions and executable variants have not been validated separately.

The DLL targets the 32-bit Windows executable. At startup it checks the expected game call sites and building-panel tables before installing its hooks. If the executable does not match, the mod reports an error and leaves the game code unchanged.

## Installation

You need Patrician III and the P3Modding modloader.

1. Download patrician-build_anywhere-0.2.0-beta.zip from the [Releases](https://github.com/onethree7/patrician-build_anywhere/releases) page.
2. Extract it into the game folder, keeping the mods directory structure. Copy mods\build_anywhere.dll into the game's mods folder.
3. Start the game with Patrician3_modloader.exe.

There is no configuration file. Remove mods\build_anywhere.dll to uninstall.

## Something went wrong?

Open a [GitHub Issue](https://github.com/onethree7/patrician-build_anywhere/issues) and include:

- Game edition and the Patrician3.exe file version or SHA-256 hash.
- P3Modding modloader version.
- Town, building type and the kind of ground where the preview or placement failed. For demolition, the building type and its owner.
- Steps to reproduce, expected result and what happened instead.
- A screenshot and relevant modloader log, if available.

Please do not attach a save unless you are comfortable making it public. A light preview only confirms that the mod accepts the location's terrain and footprint; it does not skip the game's normal construction checks.

## For developers

Rust and the Windows target i686-pc-windows-msvc are required. From the project folder:

    rustup target add i686-pc-windows-msvc
    cargo build --locked --release --target i686-pc-windows-msvc

The DLL is created at target/i686-pc-windows-msvc/release/build_anywhere.dll. Run powershell -File tools\package.ps1 to build the release ZIP and a standalone DLL in dist\.

    patrician-build_anywhere/
    ├── assets/
    │   └── build-anywhere-cover.png
    ├── Cargo.toml
    ├── Cargo.lock
    ├── LICENSE
    ├── README.md
    ├── src/
    │   ├── game_data.rs
    │   └── lib.rs
    └── tools/package.ps1

Checks:

    cargo fmt --all -- --check
    cargo test --locked --target i686-pc-windows-msvc
    cargo build --locked --release --target i686-pc-windows-msvc

## License

The mod source is licensed under the Apache License 2.0. No Patrician III game files or artwork are included.
