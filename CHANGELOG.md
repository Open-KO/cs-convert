# Changelog

## 0.1.4

- **Carry weight.** A character's weight limit is (strength + strength from equipment) × 50, as in the stock game. It
  no longer grows with the character's level.
- **Task bar posture button.** The sit and stand buttons were swapped: a standing character now sees the sit-down
  button, and a sitting character the stand-up button.

Still built against the Crescent Siege engine 0.1.3.

## 0.1.3

- **Engine 0.1.3.** `cs-convert` is built against the Crescent Siege engine 0.1.3, and the packages it writes need
  engine 0.1.3 or later to pack and serve.
- **Beginner-helper quest.** Every conversion with server data now holds quest 50, the beginner helper. A character
  below level 30 that has never had it gets it when logging in, and it is completed at level 30. When your server
  data has no quest 50, the package holds a hidden one that stays out of the quest lists.
- **Graduation effect.** Completing the beginner-helper quest at level 30 now also plays your client's graduation
  effect on the character.
- **Logout countdown.** The logout countdown shows your client's own countdown text, with the seconds left.
- **Argument declarations.** Strings that the game server fills with values, such as the item named in an item's
  expiry and wear notices and the amount in the party level-up award, now declare their arguments, so a text can
  place them in any order. When the text in your client uses a placeholder that its declaration lacks, the string is
  written without a declaration and the report lists it.
- **README.** A realm needs your server data export, so the README converts with `--server` throughout. The quick
  start plays the result with the engine's `cs-playtest` download and no longer needs the engine source or Rust.
