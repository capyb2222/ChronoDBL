# ChronoDBL

A local server emulator for the game Dragon Ball Legends (global v6.34.0). Featurewise, we have gacha, characters building, supporters, friends and friend battle.

Not affiliated with or endorsed by Bandai Namco or Dimps. Game files, keys, captures and
player saves stay out of version control. For use with a client you already own.

## Requirements

- [Rust](https://rustup.rs)
- [MuMu Player](https://www.mumuplayer.com) with root access and a writable system disk turned on, both in its settings. Restart MuMu after changing them. Another emulator works if you change `[emulator]` in `config.toml`.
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
| `find gogeta` | search characters, supporters and equipment |
| `equipment Outta the Way!` | get that equipment with maxed effects |
| `equipment all` | get every equipment you are missing |
| `max DBL102-04U` | level 5,000, 9,999 Z Power, Arts Boost 99 |
| `zenkai DBL81-02S` | 7,000 Zenkai Power for a character you own, nothing else |
| `supporter babidi` | get that supporter at level 99, also takes `owned` or `all` |
| `level 5000` | set the level of every character you own |
| `bot fusion` | pick who you fight in Training, see [Training against bots](#training-against-bots) |
| `me` | show what you have |
| `player` | show who has an account here, `player <name>` picks who the commands apply to |
| `delete` | delete your account and restart the game with a new one, asks first |
| `speed 20`, `speed 1` | speed up the game and its animations, or go back to normal |
| `restart` | restart the game on the emulator |
| `disconnect` | undo every change to the game and emulator, then close |
| `stop` | close the server |

The game only reads your account when it starts, so type `restart` after a change to see it.
Amounts can be written as `50000`, `50,000`, `50k` or `5m`.

`max` takes a card number, a name that fits one character, `owned` or `all`. A character you do not own yet is added. `zenkai` works the same way but only on characters you own, and the game turns Zenkai on from 7 stars. An awakened equipment has the same name as the normal one, so `equipment` gives both, with one copy for each ability it can have.

Commands apply to the player who is in the game, or to the last one who played. They can also be piped in: `echo "cc add 500" | cargo run --release`.

## Training against bots

In the game, open PvP, then Training, and pick a party. The opponent is a bot that the game plays by itself. Nothing is won or lost.

By default it has a copy of the party you picked, with the same characters, equipment and supporters. Type `bot` in the server window to see the other teams, `bot fusion` to pick one, `bot random` for a new one each match and `bot mine` to go back. It counts from the next match, without a restart.

The teams are lists of card numbers under `[bots]` in `config.toml`, so you can change them or add your own. `opponent` is the one the server starts with. The game shows the first 10 letters of a team name.

The game brings everyone in Training to the same level and stars. It also rolls the effects of the bot's equipment itself, so those can differ from yours. The other teams have no equipment.

## Friend battle

Both players need this server on their own computer, and the same version of the game. One of you hosts, the other joins.

**Host:** set `bind = "0.0.0.0"` under `[server]` in `config.toml` and start the server. The window shows the address your friend needs. If Windows asks about the firewall, allow it.

**Friend:** set `join = "<host address>"` under `[friends]` in `config.toml`, then start the server and the game. Your account is then kept by the host.

In the game, open PvP, then Friend Battle. One player creates a lobby, the other enters its code. The code has 16 digits, even though the game asks for 19 characters. To use Invite instead, add each other as friends first.

**Adding friends:** everyone with an account on the host can be found by friend ID on the Friend screen, in the menu of the game. The other player accepts the request on the same screen. An ID has 8 digits. The game asks the host for it every time it starts, so restart the game if it shows an old one. Typing `player` in the server window of the host also shows everyone's ID.

On the same network that is all. Over the internet, the easy way is a private network such as [Tailscale](https://tailscale.com), using the address it gives the host. The other way is to forward TCP 34210-34211 and UDP 34210-34231 to the host and put the public address in `address` under `[friends]`.

Anyone who can reach the host can make an account on it, so only open it to people you know.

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
