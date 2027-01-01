# CLI et MCP

`dist\chroma-cli.exe list` décrit le catalogue. Chaque commande retourne du JSON. Le second argument accepte un objet JSON ou `-` pour lire l’entrée standard. Les erreurs générales vont sur stderr avec code 1. Un refus structuré ou un succès partiel reste sur stdout avec code 2. Contrôle les résultats par zone. Un dépassement de délai exige une relecture avant de réessayer.

```powershell
$cli = '.\dist\chroma-cli.exe'
& $cli status
& $cli inventory
& $cli rgb.check
& $cli sensors
& $cli profiles.list
& $cli razer.check
& $cli display.read
'{"colors":{"keyboard":"#FFFFFF","ring":"#A900FF","logo":"#A900FF","monitor":"#A900FF"}}' | & $cli rgb.plan -
'{"channel":"kraken_fan","preset":"balanced","source":"liquid"}' | & $cli cooling.preset -
```

`rgb.plan` ne fait aucun envoi. `rgb.apply` accepte le même objet `colors` avec les seules zones à modifier. Les clés sont `monitor`, `board`, `ring`, `logo`, `keyboard`, `mouse` et `dock`. Pour la chaîne adressable reliée à la carte mère, préciser `boardLeds` de 1 à 120. `pixels` est une table facultative de listes de couleurs par LED, détaillée dans [le guide RGB](materiel-rgb.md). `rgb.test` exige en plus `restore` avec les mêmes zones, `known=true` et, si nécessaire, `restorePixels`. Les envois physiques nécessitent toujours `confirm=true`. Ne donne pas cette confirmation pour un test dont les valeurs de retour sont inconnues.

`display.read` est une interrogation DDC/CI demandée à part. `display.set` exige une cible `control` figurant dans la réponse, une valeur entière `value` et une confirmation. Vérifier `verified`. `cooling.check` examine les accès au refroidissement sans élévation. Les actions de préparation et de simulation ne déclenchent aucune écriture. `cooling.kraken_apply` et `cooling.kraken_full` exigent une confirmation explicite pour remplacer les deux courbes sur liquide. Les commandes continues ASUS et NVIDIA dépendent du processus de surveillance ouvert par l’interface. [Format et exemples](refroidissement.md)

Lance `chroma-cli.exe mcp` pour le serveur stdio. Les outils s’appellent `chroma_inventory`, `chroma_rgb_plan`, `chroma_sensors`, etc. Le serveur lit une requête JSON-RPC par ligne. Aucune écoute réseau. Les actions GUI pour le démarrage, le SDK Aura, le bureau ou le son restent exclues.

Le RustPilot local possède son propre adaptateur `chroma`. Commencer par `rustpilot status chroma` puis `rustpilot list chroma`. Les commandes `rustpilot chroma app.status` et `rustpilot chroma inventory` interrogent le binaire Chroma. Ses commandes `scenes.*` possèdent un stockage distinct des profils de l’éditeur. Depuis la 0.3.5, les commandes natives `razer.check` et `rgb.apply` utilisent directement les interfaces USB Razer. Les anciennes commandes intégrées `razer.current` et `razer.apply` de RustPilot restent propres au connecteur RustSynapse. Le serveur MCP de Chroma est fourni sans modification de la configuration globale.
## Ajouts de la version 0.2.0

- `rgb.probe` nécessite `confirm:true` et `target:"board"` ou `target:"monitor"`. Il envoie des requêtes HID de configuration. Le pilote refuse les conflits et ne change ni couleur ni mode. Avec `exclusive:true`, uniquement pour `board`, la CLI peut suspendre temporairement LightingService via le relais vérifié. Elle attend la réponse USB puis le retour du service si elle l’a suspendu. Ce diagnostic ne lance aucun dialogue Windows. La suspension interrompt les effets ASUS.
- `kraken.probe` nécessite `confirm:true`. Il prend une lecture exclusive et ponctuelle du Kraken X2, CAM et ses auxiliaires fermés. Une erreur laisse l’appareil intact. Ne pas initialiser le contrôleur pour résoudre une erreur de lecture.
- `rgb.apply` accepte `boardLeds:120` pour couvrir les 120 positions de la prise ARGB déclarées sur la B550-F. Sans longueur, la CLI se limite aux LED fixes. `boardGen1:true` bascule la prise en Gen1. `boardStatic:true` sélectionne la couleur fixe du firmware AR42 vérifié, sans commande de sauvegarde flash. Ces deux options sont exclusives. La voie fixe embarquée est incompatible avec une liste par LED.
- Les commandes `direct.start`, `direct.status`, `direct.stop`, `direct.keep` et `direct.resume` restent dans l’interface de bureau. L’assistant est spécifique à LightingService. Aucun nom de service ou programme externe n’est accepté. Le champ `access` indique `relay`, `direct` ou `windows`. Seul ce dernier parcours demande l’élévation temporaire. La conservation à la fermeture attend `phase:"kept"`. La reprise après une nouvelle ouverture nécessite le relais personnel.

## Version 0.3.8

- `sensors` lit les rapports spontanés du Kraken X2. `kraken_shared` indique l’ouverture partagée en lecture seule et `kraken_cam_active` la présence du client CAM ou de son auxiliaire, indépendamment de `cam_service_active`. `kraken_online` confirme la mesure, `kraken_auto` indique le mode automatique et `kraken_watching` le suivi de session demandé manuellement. Les mesures sont `liquid_temp`, `pump_rpm`, `fan_rpm` et `firmware`. La lecture ne commande aucun moteur et ne requiert pas CAMService. En cas d’échec, consulter `reasons.liquid_temp`.
- `razer.check` peut maintenant lire les périphériques quand RustSynapse est ouvert et inactif. Dans ce cas, Chroma vérifie l’état déclaré via RustPilot. Le statut est vérifié de nouveau avant de fixer la couleur. Aucun profil ou réglage RustSynapse n’est écrit.
- Pour la B550-F AR42 identifiée, la réactivation de la sortie est intégrée aux envois de couleur sur le ruban. Aucun changement de contrat pour `rgb.apply`. Voir le [guide des LED](materiel-rgb.md#relais-personnel-asus).
- Depuis la version 1.1.1, sur cette carte en Gen1, la CLI `rgb.apply` renvoie la même trame complète 24 fois après le premier envoi, avec une pause de 65 ms entre deux trames. `profileRepeated: true` indique que la série s’est terminée. La couleur physique reste à confirmer. Le test temporisé `rgb.test` conserve sa séquence d’origine.
- Depuis la version 1.1.2, l’éditeur peut maintenir la couleur du ruban Gen1 après l’activation d’un profil ou un réglage manuel. Avant un envoi ponctuel sur `board` depuis la CLI ou une autre instance, verrouille la tour dans l’éditeur ouvert. Sinon ses rappels peuvent remplacer la couleur envoyée. La CLI ne démarre aucun maintien.

## Version 0.3.0

- L’interface de bureau réserve `cam_direct.start`, `cam_direct.status` et `cam_direct.stop` à CAMService. Elle réserve aussi `kraken.watch` et `kraken.unwatch` au suivi explicite. Le démarrage de chaque fonction requiert une confirmation. Les commandes de prêt et de suivi ne sont pas exposées par la CLI ni le serveur MCP.
- Le mode direct de session a été préparé pour le Kraken X2 en version 6.2 avec les mesures observées sur ce PC. Il demande 15 à moins de 40 °C de liquide, 1 600 à 3 500 tr/min pour la pompe et 750 à 3 500 tr/min pour le ventilateur. Ces seuils conservateurs décident du maintien de la suspension. Ils ne représentent ni des limites constructeur, ni des consignes de régulation. Seul le processus de bureau signale les mesures à l’assistant de restitution.
- Les commandes `rgb.check` et `rgb.apply` attendent que la lecture exclusive du Kraken soit terminée avant son inventaire USB. Un retour `sent` indique un envoi accepté par Windows. La vérification visuelle reste distincte.

## Écran ASUS dans la version 0.3.3

Les trois commandes suivantes ont été intégrées au catalogue RustPilot pour Chroma. Utiliser d’abord `rustpilot status`, puis `rustpilot list chroma`.

- `rustpilot chroma front.read` lit le voyant d’alimentation du PG32UCDMR. Le booléen `value` donne son état et `verified` indique que la lecture a abouti.
- `front.set` exige les booléens `expected` pour la valeur relue, `value` pour la cible et `confirm` pour l’accord. Le programme contrôle l’identité de l’écran, relit la valeur avant l’envoi et vérifie le résultat ensuite. La commande ne touche pas à la couleur arrière.
- `front.menu` accepte uniquement `open` et `confirm`, tous deux booléens. Elle ouvre ou ferme le menu matériel sans déplacer la sélection. `verified` reste faux car la commande ASUS ne renvoie pas l’état visuel du menu.
- Les flèches et la validation du menu sont réservées aux commandes individuelles de l’utilisateur dans l’interface de Chroma. Le réglage de la projection n’est pas appliqué par une scène. Voir le [guide du moniteur](materiel-rgb.md).

Dans le catalogue RGB, `monitor` désigne uniquement le dos de l’écran. La version 0.3.3 de l’interface le laisse hors sélection à chaque ouverture. Une commande CLI comprenant explicitement cette cible peut toujours modifier le dos.

## Accès aux contrôleurs dans la version 0.3.4

Le résultat de `rgb.check` distingue désormais le service **ASUS LightingService** des applications **Aura**. Chroma propose la suspension temporaire uniquement pour un service identifié seul sur le contrôleur choisi. La vérification des droits de configuration et du binaire de CAMService est effectuée par l’assistant après consentement Windows, avant tout arrêt. Les autorisations se donnent dans l’application. Les commandes de gestion de l’éclairage ne sollicitent pas d’élévation.

## Diagnostic thermique en lecture seule

`cooling.check` fonctionne avec les droits de l’appelant. Dans la session de refroidissement, `asus.provider` donne la voie de commande et `asus.direct` donne la compatibilité déduite des seules lectures. `verified:false` signifie que la commande et la restitution n’ont pas été testées.

Depuis la version 0.3.20, `cooling.diagnose` avec `{"confirm":true}` demande l’autorisation Windows pour lire la configuration de la B550-F, comparer deux mesures directes et, si disponibles, les rapprocher des sondes ASUS. Le processus de diagnostic utilise des tubes privés, accepte une seule lecture et n’initialise aucun moteur de régulation. Aucun argument de prise, registre ou courbe n’est accepté. Le connecteur RustPilot correspondant doit annoncer cette action avant usage.

## Diagnostic de la tour depuis la version 0.3.18

Dans la CLI et RustPilot, `rgb.check` ajoute `boardAccess`. Le champ `access` indique `relay`, `direct`, `windows` ou `unavailable`. Le champ `automatic` indique si le compte peut demander une suspension sans élévation. Ces champs décrivent les droits au moment du contrôle. La disponibilité USB immédiate reste indiquée par `devices[].ready`. La vérification ne lance aucun assistant et ne modifie aucun service.

## Éclairage en direct dans la version 0.3.7

La CLI native accepte `rgb.check` avec `{"target":"board"}` pour contrôler uniquement la disponibilité de la carte, sans attendre le verrou des sondes NZXT. L’éditeur utilise ce contrôle après autorisation. En mode Gen1, après un envoi accepté, la dernière couleur est réappliquée une fois au canal adressable après 300 ms de repos. Cette reprise ne demande aucune élévation et s’annule en cas de nouveau choix, de changement de contrôleur ou de verrouillage. Le résultat `verified: false` reste distinct d’une confirmation visuelle.

L’éditeur envoie `rgb.live` dès une modification manuelle sur une zone déverrouillée. Cet appel interne est réservé à la WebView. Le sélecteur de profil rapide envoie la scène, les aperçus et les règles désarmées ne font aucun envoi. Les confirmations restent obligatoires pour les commandes externes qui écrivent sur le matériel et pour le test temporisé avec restauration.

Pour la B550-F détectée avec LightingService comme seul concurrent, `rgb.check` indique `ready: false` et `needsExclusive: true`. Une demande d’écriture sur `board` renvoie `exclusiveRequired` sans envoyer de couleur. À partir de la version 0.3.19, l’éditeur prépare par défaut la tour dès l’ouverture visible et attend une réponse USB compatible avant d’envoyer la première couleur demandée. Après un refus ou une restitution volontaire, **Renvoyer** permet un nouvel essai. La CLI ne lance aucune demande Windows. CAMService seul reste compatible avec l’éclairage Kraken si le service reste stable et que l’ouverture réussit en mode exclusif.

`razer.check` renvoie `transport: "hid"`, un état par périphérique dans `lights`, la batterie et les derniers relevés. `rgb.apply` envoie directement une couleur fixe et contrôle la relecture. Le mode temporaire de l’éditeur est suivi d’une écriture fixe après 500 ms de repos. Les lectures des réglages fixes ne prouvent pas la couleur d’une trame temporaire.
