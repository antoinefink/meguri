# Meguri

Meguri is my personal full rebuild of Anki for the Apple ecosystem. Its goal was to better align with Apple's UI and offer a few features I felt were missing.

The main features are:
* Mostly compatible with Anki (I have a dozen decks and note types, as well as thousands of cards, and have experienced no trouble)
* Design aligned with Apple's principles
* Optimized for iPhone Duo and macOS, although it also works on regular iPhones and iPads
* Custom sync server compatible with Anki that includes an MCP, account management, a browser, and backups
* Doesn't include any Anki code (a clean room was systematically used to ensure compatibility without copying code)
* MIT license (from what I understand! Check how the clean room worked to form your own opinion)

### Screenshots

#### macOS

| Today | Browse | Statistics |
| :---: | :---: | :---: |
| [<img src="docs/screenshots/macos-today.png" alt="macOS Today with activity calendar" width="220">](docs/screenshots/macos-today.png) | [<img src="docs/screenshots/macos-browse.png" alt="macOS Browse with note list and inspector" width="220">](docs/screenshots/macos-browse.png) | [<img src="docs/screenshots/macos-statistics.png" alt="macOS Statistics with knowledge and retention charts" width="220">](docs/screenshots/macos-statistics.png) |

#### iOS

| Decks | Review prompt | Review answer | Statistics |
| :---: | :---: | :---: | :---: |
| [<img src="docs/screenshots/iphone-decks.png" alt="iOS Decks with deck list and activity calendar" width="160">](docs/screenshots/iphone-decks.png) | [<img src="docs/screenshots/iphone-review-question.png" alt="iOS review showing the card prompt" width="160">](docs/screenshots/iphone-review-question.png) | [<img src="docs/screenshots/iphone-review-answer.png" alt="iOS review showing the answer and rating buttons" width="160">](docs/screenshots/iphone-review-answer.png) | [<img src="docs/screenshots/iphone-statistics.png" alt="iOS Statistics showing reviews over time" width="160">](docs/screenshots/iphone-statistics.png) |

### Download
On the Releases page, you can download the latest version of Meguri for macOS. For iOS and iPadOS, you will have to build it yourself for now (Claude or Codex can do that for you).

### License

Meguri's independently authored code is released under the [MIT License](LICENSE).

Because Anki's core is licensed under the AGPL, I used a clean-room development process to achieve compatibility. The agents writing specifications were kept separate from those implementing them. You can read more about [how the clean room worked](docs/process/provenance.md).

I'm not a lawyer. If your use of Meguri depends on its licensing status, I encourage you to conduct your own assessment.
