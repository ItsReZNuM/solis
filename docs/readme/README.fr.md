<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="../../marka/solis-logo-koyu.svg">
  <img src="../../marka/solis-logo-acik.svg" alt="Solis" width="340">
</picture>

<h3>La barre des tâches de Windows 11, à votre façon.</h3>

<p>Choisissez vos widgets, glissez-les où vous voulez, prenez un thème. À la fermeture, la barre de Windows revient aussitôt.</p>

<p>
<a href="https://github.com/UmutCanYT2009/solis/releases/latest"><img src="https://img.shields.io/github/v/release/UmutCanYT2009/solis?style=flat-square&color=F95F41&label=solis" alt="Release"></a>
<img src="https://img.shields.io/badge/Windows-11-4A201E?style=flat-square" alt="Windows 11">
<img src="https://img.shields.io/badge/Rust-2024-4A201E?style=flat-square" alt="Rust">
<a href="../../LICENSE"><img src="https://img.shields.io/badge/GPL-3.0-F95F41?style=flat-square" alt="GPL-3.0"></a>
</p>

<h3><a href="https://github.com/UmutCanYT2009/solis/releases/latest">⬇ Télécharger pour Windows</a></h3>

<sub><a href="../../README.md">English</a> · <a href="README.tr.md">Türkçe</a> · <a href="README.de.md">Deutsch</a> · <a href="README.es.md">Español</a> · <b>Français</b> · <a href="README.pt.md">Português</a> · <a href="README.ru.md">Русский</a> · <a href="README.ar.md">العربية</a> · <a href="README.fa.md">فارسی</a> · <a href="README.zh.md">中文</a></sub>

<br><br>

<img src="../../docs/img/solis-en.png" alt="Barre Solis, panneau de l'île et réglages rapides" width="100%">

</div>

## Pourquoi Solis

<table>
<tr>
<td width="50%" valign="top"><b>🧩 Vous l'organisez</b><br>Plus de 100 widgets : horloge, météo, calendrier, tâches, système, marchés, actualités, notes et plus. Glissez-les sur la barre, sortez-les pour les retirer.</td>
<td width="50%" valign="top"><b>🏝️ L'île</b><br>Horloge, musique et minuteur au centre de la barre. Au survol s'ouvre un panneau où le soleil ou la lune suit votre journée.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>🔎 Tout trouver</b><br>Applications, fichiers, paramètres Windows, calculs et devises dans un seul champ. Avec la touche Win si vous le souhaitez.</td>
<td width="50%" valign="top"><b>🎛️ Réglages rapides</b><br>Son, réseau, Bluetooth, luminosité, mode d'alimentation et volume par application.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>📋 Historique du presse-papiers</b><br>Textes, images et fichiers avec Win+V. En mémoire seulement ; les éléments épinglés sont chiffrés.</td>
<td width="50%" valign="top"><b>🪟 Outils de fenêtres</b><br>Aperçus en direct, dispositions enregistrées, sélecteur de fenêtres et une barre pour le travail, les jeux ou l'école.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>🎨 Votre style</b><br>18 thèmes dont le verre, couleurs d'accent, coins et un style classique pleine largeur. En bas, en haut, à gauche ou à droite, sur chaque écran.</td>
<td width="50%" valign="top"><b>🌍 10 langues</b><br>L'application suit la langue de Windows, ou celle que vous choisissez.</td>
</tr>
</table>

<img src="../../docs/img/duzen-en.png" alt="Votre style" width="100%">

## Installation

1. Téléchargez **solis.exe** depuis la [dernière version](https://github.com/UmutCanYT2009/solis/releases/latest).
2. Lancez-le et choisissez ce que Solis prend en charge. S'il démarre avec l'ordinateur, il se copie dans `%USERPROFILE%\.solis\bin`.
3. Clic droit sur la barre, puis **Modifier la barre**.

> [!NOTE]
> Le fichier n'est pas encore signé : Windows peut afficher un avertissement SmartScreen bleu au premier lancement. S'il vient de cette page, choisissez **Informations complémentaires > Exécuter quand même**, ou compilez-le vous-même.

Conçu pour Windows 11 (64 bits). Pour le retirer, désactivez **Démarrer avec l'ordinateur** dans Modifier > Comportement, fermez Solis depuis le menu du clic droit, puis supprimez le dossier `.solis`.

## Confidentialité

Solis n'a ni serveur, ni compte, ni télémétrie, et ne collecte rien. Les widgets contactent directement leur source, et seulement quand vous les utilisez :

| Widget | Se connecte à | Données envoyées |
| --- | --- | --- |
| Météo | open-meteo.com | la ville saisie et ses coordonnées |
| Actualités | rss.dw.com, trthaber.com | rien sur vous |
| Cours | Yahoo Finance | le symbole consulté |
| Latence | 1.1.1.1 | un ping |
| Mises à jour | github.com | seulement quand vous cliquez sur Vérifier |

## Compiler soi-même

Il faut [Rust](https://rustup.rs) et [w64devkit](https://github.com/skeeto/w64devkit/releases) (ajoutez son dossier `bin` au PATH). `rust-toolchain.toml` choisit la bonne version.

```powershell
# once, after installing w64devkit
Get-ChildItem "$(Split-Path (Split-Path (Get-Command gcc).Source))\lib\gcc\*\*\libgcc.a" | Copy-Item -Destination { "$($_.DirectoryName)\libgcc_eh.a" }

git clone https://github.com/UmutCanYT2009/solis.git
cd solis
cargo test
cargo build --release
```

Le résultat est `target\release\solis.exe`. Les réglages sont de simples fichiers texte dans `%USERPROFILE%\.solis`.

## Contribuer

Rapports de bugs, idées et corrections de traduction sont les bienvenus dans les [Issues](https://github.com/UmutCanYT2009/solis/issues). Chaque langue est un fichier : `lang/<code>/LC_MESSAGES/solis.po`.

## Licence

Solis est un logiciel libre sous [GNU GPL v3.0](../../LICENSE). Vous pouvez l'utiliser, l'étudier, le modifier et le partager ; les versions distribuées doivent rester ouvertes sous la même licence. Les mentions des bibliothèques sont dans [THIRD-PARTY.txt](../../THIRD-PARTY.txt).

L'interface est réalisée avec [Slint](https://slint.dev).
