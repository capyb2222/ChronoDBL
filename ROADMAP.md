# Roadmap

- [x] Gacha
- [x] Commands
- [x] Character building
- [x] Friend battle
- [x] Friends
- [x] Supporters

## Missing

- [ ] Item Exchange Shop, where medals and summon coins are spent
- [ ] Box, roulette and daily free gashas (series 3004000, 2003000, 4000100)
- [ ] Equipment upgrades, slot rerolls and awakening. Locking and selling have server code but
      were not tried in the game
- [ ] Friend battle was only tried in the game against a simulated friend, a full match between two
      real players is still to do
- [ ] Training against bots (PvP) has server code but was not tried in the game
- [ ] A way to open character training in the game. The server handles the call, but the client only opens
      the screen from story and battle pages
- [ ] Missions, ranking, premium pass and dispatch answer with empty defaults
- [ ] The CDN data versions are fixed in `config.toml` and go stale when the game updates

## Device policy

The phone is a read-only source for the APK. Nothing is installed, patched, rooted or hooked on
it. All changes happen on the emulator with a throwaway account.
