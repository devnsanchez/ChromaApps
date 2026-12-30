# Inventaire et suivi

Dans **Suivi**, choisis une mesure ou clique sur une ligne du tableau. Les flèches du clavier permettent de parcourir le graphique après l’avoir sélectionné. Les minima et maxima sous le sélecteur concernent la période affichée. Ceux du tableau portent sur la session. Le graphique laisse des interruptions quand une mesure manque ou que deux échantillons sont espacés de plus de dix secondes.

La cloche de chaque ligne permet de choisir une limite haute ou basse. Deux relevés consécutifs hors seuil, ou deux valeurs indisponibles pour une alerte activée, déclenchent un avertissement dans Chroma. Le seuil reste enregistré dans les paramètres. Ce mécanisme d’information dépend du relevé de Chroma. Il ne régule aucun ventilateur et ne remplace aucune protection matérielle.

L’export CSV porte sur les 1 200 derniers relevés au maximum, toutes les trois secondes en fonctionnement normal, soit environ une heure. Première colonne en UTC, séparateur point-virgule et décimales françaises. Une case vide signale une valeur manquante. Les alertes et mesures ne sont pas transmises sur Internet.

## Vérification sans commande matérielle

- `chroma-cli inventory` utilise les identifiants présents de [Configuration Manager](https://learn.microsoft.com/en-us/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_get_device_id_listw), les métadonnées HID du registre, l’EDID mis en cache et le [SMBIOS](https://learn.microsoft.com/en-us/windows/win32/api/sysinfoapi/nf-sysinfoapi-getsystemfirmwaretable). Les services sont interrogés avec le droit de consultation d’état. Les fichiers de profils sont ouverts en lecture. Aucun périphérique n’est ouvert par cette commande. Aucun rapport HID, appel DDC/CI, démarrage de logiciel ou réglage automatique.
- Le résultat identifie les modèles, les interfaces et les usages. Il omet les chemins d’instance, numéros de série et identifiants CAM. Les noms de profils restent présents. Les états des gestionnaires signalent de possibles concurrents. Une application en cours d’exécution ne prouve pas qu’elle occupe un contrôleur.
- La B550-F expose des prises et groupes théoriques dans `headers`. Le nombre de ventilateurs montés, leur branchement, le retour tachymétrique et le chaînage des LED restent à identifier. La présence d’un module Aura pour la RAM ne suffit pas à valider un éclairage.
- Vérification sur ce PC le 27 décembre 2026 avec CAM et Armoury Crate toujours actifs. Les écrans VG248 et PG32UCDMR possèdent chacun un EDID valide. Les collections HID Aura de l’écran et de la carte mère sont distinctes, respectivement `01/FF72_U:00A1` et `02/FF72_U:00A1`. Le Kraken série X2 expose `FF00_U:0001`. Les trois accessoires Razer et le récepteur Logitech apparaissent également.

## Origine et portée des mesures

| Clés de `chroma-cli sensors` | Source et interprétation |
|---|---|
| `timestamp`, `reasons` | Horodatage Unix en millisecondes et causes des champs absents. Aucune valeur manquante remplacée par zéro. |
| `cpu_load`, `cpu_clock` | Charge sur l’intervalle entre deux lectures Windows de GetSystemTimes. Au premier relevé, intervalle initial de 120 ms. Fréquence moyenne en MHz rapportée par ProcessorInformation, qui peut différer des fréquences effectives par cœur. |
| `ram_load`, `ram_used`, `ram_total` | GlobalMemoryStatusEx, en pourcentage et en Gio de mémoire physique utilisable. |
| `gpu_temp`, `gpu_load`, `gpu_clock`, `gpu_power` | GPU NVIDIA d’indice 0. [NVML](https://docs.nvidia.com/deploy/nvml-api/latest/pdf/NVML_API_Reference_Guide.pdf) du pilote Windows, chargée depuis System32. Degrés Celsius, pourcentage, MHz et watts. Aucun réglage du pilote. |
| `gpu_memory_clock`, `gpu_memory_load` | Fréquence mémoire en MHz et activité du contrôleur en pourcentage. Cette activité ne donne pas la capacité VRAM occupée. |
| `gpu_fan`, `gpu_fans` | Consigne en pourcentage et, si disponibles, cibles en tr/min par ventilateur. NVML ne garantit pas la vitesse mécanique réelle. Sur la RTX 3080 Ti de ce PC, deux cibles ont été lues. |
| `cpu_temp`, ventilateurs du boîtier | Lecture ACPI directe sur la B550-F reconnue, ou services ASUS en secours. `cpu_rpm`, `cpu_opt_rpm`, `cha1_rpm`, `cha2_rpm`, `cha3_rpm`, `aio_rpm` correspondent aux prises de la carte. Une absence reste vide. |
| `liquid_temp`, `pump_rpm`, `fan_rpm`, `firmware` | Kraken X2 uniquement. Température du liquide et retour de vitesse de la pompe et du groupe de ventilateurs raccordés au Kraken. La taille du radiateur ne se déduit pas de l’identifiant USB partagé. |

### Lecture automatique de la température CPU

Depuis la version 1.0.5, le programme d’installation de Chroma installe aussi le lecteur des sondes. Sur une carte compatible, Chroma vérifie son chemin, son compte et son mode de démarrage avant de proposer le suivi sans nouvelle demande Windows. La température s’affiche dès la première mesure valide. Le choix d’un autre graphique reste prioritaire pendant la session.

Le service **RustCore Chroma - Lecture des sondes CPU** démarre à la demande des comptes Windows en session interactive. Il lit la température CPU et les six vitesses de la carte mère puis s’arrête après 20 secondes sans demande. Il ne règle aucun ventilateur. La régulation garde ses propres autorisations et ses propres sondes. La désinstallation de **RustCore Chroma** supprime le service.

**LED et refroidissement** ouvre les commandes pour la session. **Terminer la session** dans Refroidissement ferme l’assistant partagé. En cas d’échec du lecteur, Chroma réessaie à chaque relevé. Pour restaurer un composant manquant, utilise **Réparer** dans le programme d’installation. L’activation séparée reste possible avec les anciennes installations.

### Limites CPU et boîtier

Sur la ROG STRIX B550-F GAMING non Wi-Fi, Chroma contrôle le fabricant, le modèle, le fournisseur Windows ACPI et la puce Nuvoton D42B. Il utilise ASUSHW pour lire les sondes sans dépendre des services AXSP et FanControlService. Ces services peuvent servir de secours tant que le gestionnaire ASUS est actif. Après un refus d’accès aux services, Chroma attend une minute avant de retenter la lecture ordinaire. Aucune demande de droits ne s’ouvre automatiquement.

La CLI ne récupère pas les droits de la fenêtre. Elle peut utiliser le même service de lecture automatique. Dans `sensors`, `board_automatic: true` confirme la réception d’une mesure valide du service. Le client vérifie le processus actif et l’âge du relevé. En l’absence de mesure, la température reste à `null`. Si une autorisation est nécessaire, `board_access_required` vaut `true`. Le champ `board_auto_available` indique que l’installation peut être proposée. Les champs `board_diagnostic` et `board_auto_error` précisent les éventuels échecs.

Le champ `board_provider` vaut `acpi` en accès direct. `cpu_sensor` identifie TSI0 ou CPUTIN, la sonde de la carte près du processeur. Chroma retient la plus élevée des températures valides et refuse une valeur TSI0 hors plage. Une rotation à zéro peut aussi correspondre à un câble sans retour de vitesse. Un signal de pompe reporté sur une prise ne prouve pas qu’elle commande cette pompe.

Les six retours sont lus en tr/min, avec contrôle de cohérence des deux octets. L’ordre des prises a été rapproché de la table matérielle de cette B550-F. Les références du contrôleur sont le [pilote Nuvoton](https://github.com/torvalds/linux/blob/v6.17/drivers/hwmon/nct6775-core.c) et la [prise en charge des cartes ASUS par ACPI](https://github.com/torvalds/linux/blob/master/drivers/hwmon/nct6775-platform.c#L1173).

Lors des vérifications locales, [Win32_Fan](https://learn.microsoft.com/en-us/windows/win32/cimwin32prov/win32-fan), CIM_Tachometer, [Win32_TemperatureProbe](https://learn.microsoft.com/en-us/windows/win32/cimwin32prov/win32-temperatureprobe) et les compteurs thermiques Windows ne renvoyaient aucune instance. MSAcpi_ThermalZoneTemperature a signalé une fonction non prise en charge. La lecture des instances ASUSManagement était refusée. Les méthodes de politique de ventilation listées dans le schéma ne donnent pas de tr/min. ASUSHW expose des accès bas niveau que Chroma n’a pas invoqués. Aucun fournisseur WMI LibreHardwareMonitor ou OpenHardwareMonitor actif. Aucun logiciel lancé et aucun pilote ajouté pour l’essai.

### Kraken et coexistence avec CAM

Le [guide du Kraken X2](https://github.com/liquidctl/liquidctl/blob/main/docs/kraken-x2-m2-guide.md) signale des conflits même en lecture. Depuis la version 0.3.19, le suivi automatique écoute les rapports USB en lecture partagée. Le client NZXT CAM peut rester ouvert si Windows autorise le partage. La présence d’un autre gestionnaire ou d’une mise à jour bloque le relevé. Chroma écarte aussi une mesure si l’interface USB, les composants CAM détectés ou l’identité de CAMService changent pendant la lecture. Un service absent est accepté. Un état inconnu ou transitoire interrompt la lecture jusqu’au prochain relevé. L’inventaire et les journaux de CAM ne fournissent aucune vitesse actuelle. Aucune autre source de mesures synchronisées de la pompe et du liquide n’a été validée sur ce PC sans ajout de pilote.

Le lecteur exige une seule instance `1E71:170E` et la collection HID `FF00:0001`. Il prend le même verrou que le pilote d’éclairage et demande uniquement le droit de lecture. Le suivi avancé, le relevé ponctuel et la lecture de régulation exigent une ouverture exclusive. Il écoute le rapport spontané `04`, normalement deux fois par seconde selon le [pilote Kraken X2 du noyau Linux](https://github.com/torvalds/linux/blob/master/drivers/hwmon/nzxt-kraken2.c). Après 1,1 seconde d’attente cumulée, il demande l’annulation de la lecture. Il n’émet aucun rapport de sortie ou de configuration. Il ne lance jamais `liquidctl initialize`, qui peut modifier les deux courbes. Le [pilote de référence liquidctl](https://github.com/liquidctl/liquidctl/blob/main/liquidctl/driver/kraken2.py) décrit les mesures disponibles. La révision USB `0200` ne donne pas la version du micrologiciel.

#### Relevé ponctuel autorisé

Sur cette installation, la croix réduit CAM dans la zone de notification. Windows décrit CAMService comme un relais de communication. Son état « En cours » ne permet pas de savoir s’il détient une interface USB. Un relevé ponctuel sur demande explicite peut donc laisser ce service actif. Dans la version 0.3.0, le suivi demandé explicitement dans la fenêtre peut aussi laisser le service en marche si la première lecture est exclusive. Le suivi s’arrête en cas de conflit, de changement de service, de firmware ou de chemin USB, ou après une interruption de 15 secondes. Les écritures LED exigent que le client CAM soit fermé et que le contrôleur soit accessible en exclusivité. CAMService seul peut rester actif si son identité reste stable.

1. Réserver l’essai à une période au repos, après accord pour interrompre temporairement CAM. Relever au préalable la température du liquide et les vitesses de pompe et du groupe de ventilation. Éviter tout essai en charge. [NZXT précise que les profils personnalisés peuvent cesser de fonctionner sans CAM](https://support.nzxt.com/hc/en-us/articles/48178622029851-Do-I-need-CAM-running-at-all-times-for-my-Kraken-cooler).
2. [Quitter CAM par le menu de son icône](https://support.nzxt.com/hc/en-us/articles/17117530844315-Why-is-NZXT-CAM-blurry). Attendre la disparition de NZXT CAM et de cam_helper. Ne forcer aucune fermeture et ne pas modifier le démarrage du service.
3. Depuis le répertoire de la CLI, exécuter une seule fois dans PowerShell `'{"confirm":true}' | .\chroma-cli.exe kraken.probe -`. Le relevé est refusé si des gestionnaires concurrents sont détectés, si le service est dans un état inconnu ou transitoire, si l’identité a changé ou si l’ouverture exclusive échoue. Il n’existe aucun second essai en accès partagé.
4. Relancer aussitôt CAM et vérifier le retour du profil et des mesures. Une mesure absente ou anormale, une pompe à zéro ou une hausse inhabituelle de température impose d’interrompre l’essai et de vérifier le refroidissement avant toute charge.

Une réussite fournit un horodatage, la température du liquide, les deux retours de vitesse, le micrologiciel et le champ `cam_service_active`. L’ouverture exclusive réussie à cet instant ne démontre ni l’absence permanente de conflit ni la persistance des courbes. Les tests unitaires couvrent la confirmation, le refus des auxiliaires concurrents et le décodage de trames simulées. La validation des commandes de refroidissement exige encore un mécanisme de retour sûr.

## Reprise des profils constructeur

Les fichiers JSON de `%APPDATA%\NZXT CAM\DataStorage\latest\user` sont rapprochés par leurs identifiants internes. La vue `cam` préserve les valeurs du logo, de l’anneau et du groupe global. Les valeurs 40 et 100 du mode fixe du profil observé restent dans `stored_fixed`. En mode Performance sur liquide, ce ne sont ni des tr/min ni la commande active.

Les dernières lignes compatibles de `%APPDATA%\NZXT CAM\logs\cam.log` alimentent séparément `cam.history`. Sur cette machine, le journal du 26 décembre contenait deux demandes de 17 points chacune, suivies plus tard d’erreurs de réglage. Ce journal décrit des demandes historiques. Il n’établit ni leur application, ni la courbe courante, ni un état de retour sûr.

La vue `asus` contient les scènes reconnues du fichier LightingService `LastProfile.xml` au format ASUS_AURA 1.2 et les seules options Aura activées des scénarios Armoury Crate locaux. Les champs numériques bruts sont conservés sans supposer de correspondance entre indices et prises physiques. Les scénarios ne déclenchent aucune action système.
