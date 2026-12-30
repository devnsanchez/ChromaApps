# <img src="assets/brand.svg" width="40" height="40" alt="" align="absmiddle"> RustCore Chroma

[Français](README.md) · [Official site](https://devnsanchez.github.io/RustApps/en/#RustCore-Chroma) · [Discussions](https://github.com/devnsanchez/RustApps/discussions) · [Report a bug](https://github.com/devnsanchez/RustCore-Chroma/issues/new?template=bug.md) · [Contribute](CONTRIBUTING.md)

RustCore Chroma lets you plan lighting by zone and monitor cooling on compatible Windows 11 x64 systems. Available controls depend on the detected controller and sensors.

> **Windows x64** · [Release notes and installers](https://github.com/devnsanchez/RustCore-Chroma/releases/latest)
>
> The installer described in the French guide is unsigned. Check the release notes and SHA-256 checksum before running it. A matching checksum alone does not establish publisher identity. If Windows warns you, stop and keep protection enabled.

![Simulated desktop layout with orange case lighting, blue accessories and sample temperature readings.](docs/apercus/installation.png)

## Preview a lighting scene

1. In **Mon installation** (My setup), select a zone in the drawing or in the device list.
2. Pick a colour and compare the selected zone with the rest of the layout. The working scene is separate from the device settings.
3. Explore cooling in the simulator. The readings in this image are fictional. No hardware commands were sent.

## Requirements and limits

Keep your original controller settings available. A sent command does not prove that the hardware applied it. USB reconnection and cooling behaviour still need bench testing on the relevant devices.

## Give feedback without installing

In the [setup preview](docs/apercus/installation.png), what would help distinguish simulated readings from live ones? [Share your answer in RustApps Discussions](https://github.com/devnsanchez/RustApps/discussions) and mention **RustCore Chroma**. English and French are both welcome.

Check the version in the release notes before testing an upgrade. For a code change, see the [build instructions in French](README.md#construire-et-vérifier) and the [contribution guide](CONTRIBUTING.md).

[Privacy](PRIVACY.md) · [Report a security issue privately](SECURITY.md) · [License](LICENSE)
