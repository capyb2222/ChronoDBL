# ChronoDBL

A local server emulator for the game Dragon Ball Legends (global v6.34.0). Featurewise, we only have gacha and characters building, PVP might come later.

Not affiliated with or endorsed by Bandai Namco or Dimps. Game files, keys, captures and
player saves stay out of version control. For use with a client you already own.

## Requirements

- [Rust](https://rustup.rs)
- [MuMu Player](https://www.mumuplayer.com) with root access turned on. Another emulator works if you change `[emulator]` in `config.toml`.
- Dragon Ball Legends v6.34.0, installed in MuMu. Turn off auto-update in the Play Store since new version WILL break (You have to wait for update)

## Playing

1. Open MuMu.
2. Double-click `start.bat`, or run `cargo run --release` in this folder.
3. Wait for the green line, then start the game.
4. On a fresh install, choose "Start New Game" when it asks. The game then downloads its data.

The first time, the server sets up the installed game by itself. A new account is created when you log in, with the tutorial already done. If you install the game again, your save moves to the new install. To keep one save per install instead, set `single_player = false` in `config.toml`.

## Commands

Type these in the server window. Tab completes names, and the up arrow key repeats the last line.

| Command | What it does |
| --- | --- |
| `cc add 50000`, `cc minus 20000`, `cc set 0` | change Chrono Crystals |
| `zeny add 5m` | change Zeny |
| `tickets add 100` | change every ticket that works on an open banner |
| `find gogeta` | search characters and equipment |
| `equipment Outta the Way!` | get that equipment with maxed effects |
| `equipment all` | get every equipment you are missing |
| `max DBL102-04U` | level 5,000, 9,999 Z Power, Arts Boost 99 |
| `zenkai DBL81-02S` | the same plus Zenkai VII |
| `level 5000` | set the level of every character you own |
| `me` | show what you have |
| `delete` | delete your account and restart the game with a new one, asks first |
| `speed 20`, `speed 1` | speed up the game and its animations, or go back to normal |
| `restart` | restart the game on the emulator |
| `disconnect` | undo every change to the game and emulator, then close |
| `stop` | close the server |

The game only reads your account when it starts, so type `restart` after a change to see it.
Amounts can be written as `50000`, `50,000`, `50k` or `5m`.

`max` and `zenkai` take a card number, a name that fits one character, `owned` or `all`. A character you do not own yet is added. An awakened equipment has the same name as the normal one, so `equipment` gives both, with one copy for each ability it can have.

Commands apply to the player who is in the game, or to the last one who played. They can also be piped in: `echo "cc add 500" | cargo run --release`.

## Settings

Everything that can change is in `config.toml`!

The window shows the short version of what happens. Every request is in `logs/game.log`.

## Speed menu

Press Ctrl + L while the MuMu window (should work in any emulator) is in front to open or close a small menu over the game. Drag the menu by any empty spot to move it.

It speeds up the whole game, not only the animations.

## Game data

Characters, banners, equipment and names come from the game you installed, so there is nothing extra to download. The server reads them once, after the game has downloaded its own data, and keeps a copy in `data/master`. They belong to the game, so they are not in this repository.

## License

[AGPL-3.0](LICENSE). (Only this server)
