# <img src="assets/brand.svg" width="40" height="40" alt="" align="absmiddle"> RustCore Chroma

<!-- rustapps-community -->
[English](README.en.md) · [Site officiel](https://devnsanchez.github.io/RustApps/#RustCore-Chroma) · [Discussions](https://github.com/devnsanchez/RustApps/discussions) · [Signaler un bug](https://github.com/devnsanchez/RustCore-Chroma/issues/new?template=bug.md) · [Contribuer](CONTRIBUTING.md)
<!-- /rustapps-community -->

RustCore Chroma permet de **régler l’éclairage du PC et de suivre son refroidissement** sous Windows 11 x64. Choisis une couleur par zone ou synchronise plusieurs appareils. Les commandes de ventilation et de pompe dépendent du contrôleur et des sondes reconnus.

[Première scène](#première-scène) · [Mesures](#suivre-les-mesures) · [Refroidissement](#piloter-le-refroidissement) · [Installation](#installation)

![Tour orange et périphériques bleus dans le plan du bureau, avec la roue des couleurs et les mesures de température](docs/apercus/installation.png)

*Le profil Crépuscule et les mesures de cet exemple sont fictifs. La tour est orange, le Kraken est doré et les périphériques sont bleus. Aucun réglage n’a été envoyé au matériel.*

<details>
<summary>Voir la même installation en thème clair</summary>

![La même installation de démonstration dans le thème clair](docs/apercus/installation-clair.png)

</details>

Sur une carte mère compatible, ouvre **Suivi** pour lire la température CPU. Pour agir sur les appareils, choisis **LED et refroidissement** puis sélectionne une zone dans **Mon installation**. Pour découvrir le refroidissement, commence avec le simulateur.

> **[Dernière version stable pour Windows x64](https://github.com/devnsanchez/RustCore-Chroma/releases/latest)** · Pour une installation manuelle, vérifie le SHA-256 indiqué sur la page de téléchargement. En cas d’alerte, arrête l’installation et garde les protections Windows actives.
>
> Les [essais sur Windows Server 2025 x64](https://github.com/devnsanchez/RustCore-Chroma/actions/runs/52739320367) ont validé l’installation neuve et la mise à niveau depuis la 0.3.20 avec données fictives. Utilisez le simulateur. La reprise après une déconnexion USB reste à tester sur banc. [Sécurité](SECURITY.md) · [Données personnelles](PRIVACY.md)

## Éclairage des ventilateurs en version 1.1.3

Sur la B550-F AR42 en mode **Compatibilité ARGB Gen1**, les ventilateurs pouvaient revenir à l’arc-en-ciel quelques secondes ou minutes après le choix d’une couleur. Active ton profil ou règle la couleur de la **Tour**. Chroma continue d’envoyer les couleurs de la tour tant que la session reste ouverte, y compris dans la zone de notification. La vitesse des ventilateurs et de la pompe reste inchangée.

Verrouiller la tour, rendre le contrôle à ASUS ou quitter Chroma arrête le maintien. En cas de conflit ou de déconnexion USB, consulte **Détail des envois** puis réactive ton profil une fois la carte disponible. Chroma n’envoie rien au démarrage.

## Nouveautés de la version 1.1.0

Dans **Mon installation**, le dessin de la tour reflète les couleurs de la scène. Si la disposition initiale ne comprend pas d’écran, les repères indiquent la couleur de base de chaque zone de la tour. Sélectionne un repère pour régler cette zone. Si tu déplaces un appareil, les repères fixes s’effacent pour laisser place à ta disposition.

La roue graduée et la barre de luminosité reprennent la couleur sélectionnée. **Profils** montre la palette de chaque scène et le bandeau des mesures distingue les quatre courbes par leur couleur. Les thèmes clair et sombre conservent les mêmes commandes.

## Nouveautés de la version 1.0.0

La nouvelle icône identifie Chroma dans la suite. L’aperçu enregistre la scène de travail localement. Les commandes d’envoi apparaissent après autorisation. L’interface distingue les envois des couleurs effectivement relues et écarte les réponses tardives après un changement d’appareil détecté. Le test de dix secondes annule la restauration sur une interface USB différente. Le bandeau de mesures interrompt le tracé en cas de perte de sonde ou de rupture des relevés.

[Essais de la version 1.0.0 et limites](docs/essais-1.0.0.md)

## Installation

À partir de la version 1.0.5, ouvre le fichier **-setup.exe** pour Windows 11 x64. Il contient Chroma, sa CLI et le lecteur de sondes. Windows demande les droits administrateur pour installer le service sur le PC. Chroma reste dans le dossier personnel du compte et utilise WebView2. Une mise à niveau conserve les réglages de l’ancien MSI. Les paquets 1.0.5 et 1.1.0 sont non signés.

Ouvre **RustCore Chroma** depuis Démarrer. Dans les applications installées de Windows, la même entrée permet de réparer ou de supprimer Chroma et le lecteur. Sur un PC partagé, désinstaller le lecteur affecte les autres comptes. Au besoin, relance l’installateur avec **Réparer** depuis le compte concerné.

## Identifier les outils disponibles

**Diagnostic** et **Migration** listent les logiciels d’éclairage et de ventilation reconnus sur le PC. Chroma vérifie les inscriptions Windows, les services et les noms de processus sans lancer ces outils. **Actualiser** relit l’inventaire. Quand la fenêtre principale est visible, Chroma le vérifie environ une fois par minute au repos. Les utilitaires portables fermés peuvent rester invisibles.

En mode mini ou masqué, Chroma reporte les contrôles périodiques de l’inventaire jusqu’au retour à la fenêtre principale, sauf si les envois automatiques sont autorisés. Les sondes, les alertes et la régulation active continuent de fonctionner. L’historique garde jusqu’à 1 200 relevés. [Mesures de performance et tests isolés](docs/performances.md)

Les indications **Éclairage** et **Ventilation** décrivent les fonctions possibles du logiciel. Un appareil USB sans protocole prévu reste en détection seule. Chroma masque les réglages de la carte ASUS et du Kraken sur les autres configurations. Dans **Refroidissement**, la disponibilité de chaque commande dépend aussi des sondes, des droits Windows et du mode actuel du contrôleur.

## Suivre les mesures

Sur la ROG STRIX B550-F GAMING compatible, **Suivi → Température CPU** affiche le premier relevé valide sans demander de nouveau les droits administrateur. La lecture ne commande aucun ventilateur. [Fonctionnement des sondes](docs/capteurs.md#lecture-automatique-de-la-température-cpu)

La première ouverture de **Suivi** affiche une sonde qui répond, même sur un ordinateur dépourvu de sonde GPU. Sélectionne une autre mesure dans la liste ou depuis le bandeau. Chroma conserve ce choix pendant la session, y compris si la sonde cesse de répondre. Sur une fenêtre étroite, le tableau privilégie la mesure actuelle et le bouton d’alerte.

La cloche permet de fixer un seuil haut ou bas. Après deux relevés distincts consécutifs hors seuil, le tableau signale la mesure et le panneau **Alertes** précise la valeur. Le même mécanisme signale une perte de mesure. Le réglage des alertes laisse les vitesses de ventilation et de pompe inchangées.

## Changer une couleur

Quand le lecteur est disponible sur une carte compatible, Chroma ouvre le suivi et les aperçus sans demander les droits de commande. Choisis **LED et refroidissement** pour autoriser les commandes pendant la session. Si tu refuses, le suivi reste ouvert. Sans lecteur compatible, Chroma conserve la demande groupée au premier affichage de la fenêtre.

Masquer puis rouvrir la fenêtre conserve l’autorisation. Quitter Chroma y met fin. Les profils et les sauvegardes ne peuvent pas accorder cet accès. L’ouverture n’envoie aucune couleur et n’applique aucune courbe. Les réglages d’écran, les commandes des moteurs et la CLI gardent leurs propres confirmations.

Une fois les envois autorisés, dans **Mon installation** ou **Éclairage**, sélectionne une zone et déplace le curseur sur la roue. Les pastilles, le code HEX complet, les valeurs RVB ou TSV et la luminosité agissent immédiatement. **Tout synchroniser** sélectionne les zones disponibles. Les cadenas protègent les zones verrouillées. Le dos de l’écran reste exclu à chaque démarrage.

Chroma envoie la première couleur immédiatement et garde la plus récente pendant chaque envoi USB. Les contrôleurs fonctionnent en parallèle. Le dernier réglage de travail est sauvegardé localement après le geste. **Annuler** renvoie la couleur précédente. **Renvoyer** réessaie sur la sélection. Le bouton de détail et **Diagnostic** donnent le résultat par zone. L’ouverture de Chroma ne suspend pas les effets ASUS.

- **Clavier, souris et dock** utilisent directement l’USB. Aucun lancement de RustSynapse n’est requis. S’il est déjà ouvert, Chroma vérifie son activité avec RustPilot avant d’accéder aux LED. Les envois rapprochés réutilisent un seul processus RustPilot, libéré après deux secondes sans demande. Avec RustSynapse 0.10.6 ou plus récent, un verrou Windows par type d’appareil protège aussi les échanges USB dans la même session. Les trames temporaires suivent le geste. Chroma fixe et relit la dernière couleur au repos. Les profils RustSynapse, les touches, les macros et les DPI ne sont pas modifiés.
- **Détection Razer**. Le relevé des capteurs vérifie également les interfaces HID présentes environ toutes les trois secondes. Si elles changent, l’interface actualise l’inventaire et relit les appareils compatibles dès qu’elle est disponible. Un branchement ne déclenche aucun envoi de couleur.
- **Tour** sélectionne les LED de la carte ASUS et des ventilateurs. Sur la B550-F AR42 reconnue, Chroma réactive la sortie lumineuse avant d’envoyer une couleur au ruban. Le réglage Gen1 à 120 positions déjà choisi sur cette carte est conservé. Si LightingService contrôle les LED et que tu as donné ton accord ASUS, Chroma le suspend temporairement et envoie la dernière couleur choisie.
- **Kraken** reçoit les couleurs du logo et de l’anneau en une seule écriture exclusive. CAMService seul peut rester actif. Un gestionnaire concurrent ou un périphérique occupé peut refuser l’envoi. Aucune commande moteur.
- **Allumer la tour**, **Kraken** et **Couleur commune** mémorisent la couleur choisie dans l’éditeur. Les profils nommés restent inchangés. **Couleur commune** inclut les périphériques Razer disponibles et déverrouillés. L’ouverture du sélecteur seule ne change rien.

Lors d’un réglage manuel en Gen1, Chroma renvoie la dernière couleur au ruban 300 ms après la fin du geste. Sur la B550-F AR42 reconnue, l’activation d’un profil utilise à la place une première trame puis 24 rappels espacés de 65 ms, sans nouvelle bascule de la prise. La carte confirme la transmission USB. Seule l’observation des ventilateurs permet de confirmer leur éclairage.

Après cet envoi initial, Chroma renvoie la trame complète des LED de la tour avec une pause de 65 ms entre deux envois. Il réutilise la même connexion USB et les dernières couleurs transmises, y compris les réglages LED par LED. Le mode **Fixe embarqué**, l’aperçu, les tests temporisés et les envois ponctuels en ligne de commande ne démarrent aucun rappel. L’option **Garder la couleur de la tour en quittant** concerne la reprise du service ASUS. Elle ne prolonge pas les rappels après avoir quitté Chroma.

### Accès à la tour pour la session

L’autorisation d’ouverture permet à Chroma de suspendre temporairement LightingService. Cette suspension concerne tous les appareils gérés par ce service. Par défaut, elle intervient à la première couleur nécessitant un accès exclusif. Si tu as coché **Préparer la tour à l’ouverture**, Chroma vérifie la connexion USB dès l’ouverture et peut alors suspendre LightingService. La fermeture restitue le service par défaut, sauf si tu as explicitement demandé de garder les couleurs.

Chroma conserve la priorité au [relais ASUS](docs/materiel-rgb.md#relais-personnel-asus) déjà installé ou à l’accès direct. Au besoin, son assistant de session ouvre l’accès à la tour. L’interface conserve les droits habituels de ton compte. Aucun composant permanent n’est installé à l’ouverture.

Si LightingService reprend la main en cours d’envoi, Chroma réessaie avec la dernière couleur choisie et réinitialise le ruban Gen1. Si la session expire au repos, Chroma attend le prochain changement de couleur. Ces reprises utilisent uniquement les droits déjà disponibles, sans nouvelle demande Windows. Si le relais reste indisponible, consulte **Détail des envois**.

**Rendre le contrôle à ASUS** arrête les reprises automatiques. Utilise **Reprendre la tour** pour la réactiver pendant la même session, sans nouvelle demande Windows.

### Quitter en conservant les couleurs

Par défaut, la croix quitte Chroma. Si tu as déjà choisi de fermer dans la zone de notification, utilise **Paramètres → Quitter Chroma**. Chroma attend la fin des envois et la fixation des couleurs Razer. Après un envoi direct réussi à la tour, **Garder la couleur de la tour en quittant** laisse LightingService en pause pour éviter qu’ASUS réapplique son effet. L’assistant et le relais se terminent aussi. Pour réactiver les effets ASUS, utilise **Rendre le contrôle à ASUS** pendant la session ou, avec le relais personnel, à la prochaine ouverture.

La conservation vise les couleurs fixes sur les appareils alimentés. Une coupure, la reprise d’un gestionnaire ou le redémarrage du PC peuvent remplacer les couleurs. L’éditeur garde le dernier choix et **Renvoyer** le réapplique. Les animations calculées par Chroma s’arrêtent avec lui.

### Écran et accès avancés

1. Ouvre **Mon installation → Logo et pied**. Dans **Logo en façade**, clique sur **Lire le voyant**, puis sur **Éteindre le voyant** ou **Allumer le voyant** et confirme. Chroma vérifie la valeur sur le PG32UCDMR. Le logo est rouge en marche et orange en veille.
2. Pour le pied, utilise **Ouvrir le menu** et regarde le menu physique du moniteur. Avec les flèches et OK, sélectionne **Effet éclairage → Lumière en mouvement**, puis Arrêt ou Niveau 1 à 3. Le joystick du moniteur permet le même parcours. La couleur de ces deux éclairages ne se choisit pas. [Commandes ASUS et préparation du composant local](docs/materiel-rgb.md)
3. La session temporaire expire au bout de 8 h. En cas d’arrêt inattendu, l’assistant tente de rétablir LightingService. Le relais dispose de son propre délai de sécurité de 30 secondes sans contact. Les effets du SDK Aura restent liés à la session.

## Sondes et ventilation de la B550-F

Le moteur démarre avec les droits accordés à l’ouverture. Sur la ROG STRIX B550-F GAMING équipée du Nuvoton D42B, il lit la température CPU et les six retours de vitesse via le firmware ACPI. **Refroidissement** et **Migration** indiquent séparément la source des mesures et le mode de commande des prises.

Tant que le service de ventilation ASUS fonctionne, Chroma lui laisse les commandes. Si ce service est absent ou arrêté, le moteur peut relever temporairement les points des courbes Smart Fan IV reconnues. Il conserve les protections et la vitesse minimale de la courbe existante. Les réglages de la carte mère ne sont pas écrits dans le BIOS. [Mesures](docs/capteurs.md) et [conditions de commande](docs/refroidissement.md#rog-strix-b550-f-gaming)

Avant toute désinstallation, exporte tes profils Chroma et conserve les profils constructeur. L’export inclut désormais les courbes Chroma de la scène en cours. Vérifie la commande effective, la reprise des courbes et le comportement après coupure de courant. La détection des prises et les mesures USB seules ne garantissent pas la reprise des réglages. Le SDK Aura et les effets spécifiques aux constructeurs peuvent rester dépendants de leurs logiciels.

## Accès au Kraken

1. **Paramètres → Kraken NZXT** affiche automatiquement la température du liquide et les vitesses de pompe et de ventilation du Kraken X2. Les données proviennent des rapports USB. Aucune application NZXT à lancer. CAMService peut être absent, arrêté ou actif. Même si NZXT CAM est ouvert, Chroma peut écouter les mesures en lecture seule quand Windows permet le partage. Si un programme réserve le périphérique en exclusivité, Chroma affiche la cause et réessaie au relevé suivant.
2. Les options **Accès avancé à CAMService** sont facultatives. Avant de suspendre CAMService ou de quitter CAM, vérifie que le refroidissement fonctionne de façon autonome. Les profils logiciels peuvent cesser de fonctionner.
3. **Mon installation → Kraken** règle l’anneau et le logo ensemble. Pour deux couleurs différentes, sélectionne les zones séparément dans l’éditeur puis choisis leur couleur. **Paramètres → Synchroniser en violet** inclut le Kraken quand il est disponible.
4. **Relancer CAMService** termine la session. Rouvre ensuite NZXT CAM pour retrouver ses profils. L’assistant rétablit aussi le service si Chroma se ferme, si CAM revient, après 25 secondes sans mesures valides ou après huit heures. Le service seul ne relance pas l’interface de CAM.

## Piloter le refroidissement

Le simulateur est sélectionné à l’ouverture de la page, sauf si des canaux sont déjà actifs. **Terminer la session** ferme l’assistant de contrôle. Si tu le relances manuellement, Windows peut redemander les droits.

- Dans **Mesures du PC**, prépare le brouillon local. Modifier, importer ou copier des courbes ne change aucune consigne. Choisis **Appliquer au matériel…**, relis le récapitulatif puis confirme chaque envoi. Compare avec les vitesses mesurées. **Rendre le contrôle** libère le canal. **Terminer la session** libère tous les canaux logiciels.
- Sur le **Kraken X2 6.2**, le récapitulatif présente ensemble les deux courbes sur liquide. Un canal sans profil utilise Équilibré. Les courbes d’origine ne sont pas relisibles. L’envoi peut être partiel en cas de coupure USB. Le secours à 100 % remplace les deux courbes.
- Le **Simulateur** ne transmet rien et ne conserve pas les essais. Les canaux déjà actifs poursuivent leur régulation.

Consulte les [limites, protections et conditions de reprise](docs/refroidissement.md) avant le premier essai.

## Fermeture et démarrage

Dans **Paramètres → Application**, les deux options fonctionnent indépendamment.

- **Fermer dans la zone de notification** est facultatif. Une fois la case cochée, la croix masque la fenêtre. Un clic sur l’icône près de l’horloge rouvre Chroma. Un clic droit donne accès à **Quitter**. Décoche la case pour quitter directement avec la croix. Si Windows ne peut pas créer l’icône, la fenêtre reste accessible et la croix permet de quitter.
- **Démarrer avec Windows dans la zone de notification** ouvre Chroma en arrière-plan à la connexion du compte actuel. Décoche cette option avant de déplacer ou désinstaller l’application. Une entrée appartenant à une autre copie reste protégée.

## Mettre à jour Chroma

La fenêtre et le mini-moniteur reprennent la palette graphite et bleue de la suite. Les couleurs de tes appareils restent indépendantes. Au démarrage, puis toutes les six heures, même dans la zone de notification, Chroma demande à RustPilot de vérifier en arrière-plan la dernière version stable publiée sur GitHub. Si une mise à jour est disponible, l’assistant te propose d’installer le paquet Windows déjà compilé. Le contrôle nécessite une version compatible de RustPilot. Les tests, l’assistant matériel et la CLI ne déclenchent aucune vérification.

Dans **Paramètres → RustCore Chroma**, choisis **Mettre à jour**. Chroma utilise en priorité l’assistant livré avec RustApps. Une fois la mise à jour acceptée, Chroma quitte de lui-même si la scène est enregistrée et les contrôleurs libres. L’assistant le relance après vérification de l’installation. Si l’assistant attend, sauvegarde tes réglages, rends les contrôleurs et arrête les suivis actifs. Si nécessaire, sélectionne **Quitter RustCore Chroma**. Si l’assistant manque, **Voir sur GitHub** ouvre le [dépôt du projet](https://github.com/devnsanchez/RustCore-Chroma).

## Première scène

1. Dans **Mon installation**, clique sur un appareil ou sur son nom. Avec Ctrl + clic, sélectionne plusieurs zones. La touche de tabulation permet de parcourir les commandes. « Tout synchroniser » sélectionne toutes les zones. Le cadenas les protège des changements de couleur suivants.
2. Choisis une couleur ou saisis `#A900FF`. Les couleurs sont envoyées aux appareils pendant la modification. Pour une exception, sélectionne ensuite le clavier seul puis choisis le blanc.
3. Enregistre sous « Soirée ». Les profils se trouvent dans **Profils**. « Aperçu » prépare la scène localement. « Activer » et le sélecteur de profil en haut envoient la scène directement. Une animation est envoyée comme une couleur instantanée, sauf diffusion ASUS explicitement activée.
4. Sur une zone libre dont tu connais la couleur fixe de retour, « Tester 10 s » envoie la couleur puis demande sa restauration. Une déconnexion peut empêcher le retour. Pour les trois appareils Razer, la dernière lecture doit aussi correspondre à la couleur donnée, en mode fixe à 100 %. Sur un contrôleur occupé, Chroma indique la raison sans fermer le gestionnaire.
5. Le bouton d’extinction vise les LED des zones déverrouillées. Le bouton de rallumage restitue la scène de l’éditeur. Vérifie le résultat par zone. La courbe de la pompe et la luminosité de l’image ne changent pas.

## Moniteur, Kraken et accessoires

- **ASUS 4K.** Pour choisir une couleur locale sans logiciel, ouvre le menu du moniteur, désactive Aura Sync et choisis Effet éclairage → Aura RGB → Static. Pour Chroma, active Aura Sync et garde le câble de données USB. Le bouton **Paramètres → Essayer le SDK Aura** propose le mode constructeur lorsque le service ASUS est actif. Il prend le contrôle de tous les appareils Aura et peut rétablir leurs effets par défaut en quittant. Conserve ton profil ASUS. L’onglet **Écran** interroge séparément les réglages d’image DDC/CI. [Guide détaillé](docs/materiel-rgb.md)
- **NZXT.** Dans **Migration**, compare les couleurs CAM puis importe les profils fixes. Les entrées globales restent distinctes du logo et de l’anneau. Les courbes historiques se comparent depuis **Refroidissement**. Quand le client CAM est ouvert, Chroma réserve le Kraken à la lecture des mesures. Les commandes de pompe, de ventilation et d’éclairage nécessitent un accès exclusif. Évite de fermer un contrôleur indispensable au refroidissement. [Guide de ventilation](docs/refroidissement.md)
- **Suivi.** Clique sur une sonde pour son historique de session, les alertes et l’export CSV. Les tirets signalent une mesure indisponible. Le survol du bandeau explique pourquoi. [Sources des mesures](docs/capteurs.md)
- **Ambiances.** Les fonctions de niveau sonore et de couleur des bords nécessitent une activation locale. Elles ne conservent aucune image ni aucun échantillon audio. [Détails](docs/ambiances.md)

## Profils et retour

Crée des règles par nom d’exécutable ou plage horaire. La première règle applicable a priorité. Les règles produisent des aperçus jusqu’à autorisation des envois pour la session. Si une zone échoue, les envois automatiques sont désarmés. Utilise « Quitter » dans le menu de l’icône pour libérer Aura. Une seconde ouverture ramène la fenêtre.

Le fichier local `%LOCALAPPDATA%\RustCore Chroma\settings.json` possède une copie de la version précédente. **Paramètres** permet de la reprendre. L’export des profils produit un JSON réimportable. En cas de retour aux logiciels d’origine, suspends les règles, libère la session Aura, quitte Chroma, puis resélectionne les profils dans CAM, Armoury Crate et RustSynapse selon les appareils concernés. Chroma n’efface aucun de leurs fichiers.

## Construire et vérifier

Le script `./tools/Build-Update.ps1` prépare les deux exécutables dans un dossier vide, par défaut `update-out`. Il utilise PowerShell 7, Rust stable MSVC et WiX 5 sur Windows x64. En local, préciser au besoin `-Wix` avec le chemin de `wix.dll`. Il construit le relais, génère son modèle MSI neutre puis l’intègre à Chroma. Une compilation Cargo seule permet de développer sans WiX et désactive la proposition si le modèle est absent. La compilation de distribution remplace les chemins locaux du profil, du dépôt et des caches par des chemins génériques. Les scripts contrôlent les fichiers avant compression et refusent les chemins de profil Windows.

Avec Rust stable MSVC x64, les outils de compilation Visual Studio, le SDK Windows et WebView2, lance les commandes suivantes depuis le dépôt.

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --release
node --test tests/access.cjs tests/window.cjs tests/discovery.cjs
.\tools\Build-Update.ps1
.\scripts\package.ps1 -Dist .\update-out
```

Pour le MSI, utiliser WiX 5 avec `-Wix` et le chemin de son `wix.dll` ou placer `wix.exe` dans le PATH. Les fichiers d’icônes sont déjà fournis. Le [script de génération facultatif](scripts/assets.cjs) utilise Node, `@resvg/resvg-js` et Lucide. [Licence des pictogrammes](docs/LICENSE-Lucide.txt)

- `RustCoreChroma.exe --self-test` ouvre une WebView2 isolée et invisible, parcourt les neuf écrans puis écrit `%LOCALAPPDATA%\RustCore Chroma\self-test.json`. Lire la propriété `ok`. Aucun envoi de réglage matériel.
- `cargo test --release --lib resolve_kraken_without_opening_it -- --ignored` nécessite un Kraken X2 présent et lit uniquement les références PnP.
- `node tests/ui.cjs` nécessite Playwright et Chromium. Le chemin du navigateur peut être donné par `CHROMA_CHROME`. Les tests utilisent une copie isolée de l’interface, des profils en mémoire et des relevés locaux. `REFRESH=1` actualise les entrées, y compris les lectures explicites DDC/CI et RustPilot.
- `scripts\measure.ps1` mesure les processus du logiciel et du moteur d’affichage dans une session de test masquée. Les relevés du poste restent dans le rapport local `docs/validation.md`.
- [Commandes JSON et MCP](docs/cli.md)

## Licence du code original

Le code original de devnsanchez dans ce projet est distribué sous [licence MIT](LICENSE). Conservez la mention de droit d’auteur et le texte de la licence dans les copies et les parties substantielles du logiciel.

Les bibliothèques, les ressources et les composants des constructeurs conservent leurs propres conditions. Les noms, marques, logos et éléments appartenant à des tiers ne sont pas couverts par cette autorisation.
