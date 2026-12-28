# Refroidissement

## Bien démarrer

Dans **Refroidissement**, laisse « Mesures du PC » pour utiliser les relevés disponibles. Choisis un canal puis sa sonde. « Demande estimée » est le calcul de Chroma. La vitesse mesurée provient de la télémétrie du matériel. Un tiret signifie qu’aucun retour exploitable n’est disponible. Le GPU indique un pourcentage du pilote. Le Kraken indique les tr/min. La présence d’une prise sur la carte mère ne confirme ni qu’un ventilateur y est branché, ni que sa vitesse est réglable dans Windows.

Les modèles Silencieux, Équilibré et Performance sont des propositions Chroma. Déplace un point ou saisis ses coordonnées pour personnaliser la courbe. « + Point » partage le plus grand intervalle. « × » supprime un point intermédiaire. Les points extrêmes fixent les bornes. Changer de sonde reconstruit les points du modèle sélectionné. Une courbe personnalisée repart du modèle Équilibré en cas de changement de sonde.

« Maximum CPU / GPU » donne deux courbes. Sélectionne l’onglet de la sonde à modifier. Les pointillés représentent l’autre sonde. La plus forte demande de ventilation l’emporte, quelle que soit la sonde la plus chaude. Le moteur affiche les deux demandes et l’origine de la priorité. Les filtres appliquent un lissage exponentiel, une bande d’hystérésis en points de pourcentage et deux temporisations indépendantes. Les protections passent avant ces calculs.

**Enregistrer les réglages** conserve les brouillons de cette page localement. Fais-le avant de changer de page. Les courbes et le câblage déclarés se trouvent dans la section `cooling` des réglages. Le simulateur, ses incidents et ses mesures artificielles ne sont pas sauvegardés. Changer de scène lumineuse, fermer l’application et charger un profil ne déclenchent aucune écriture de refroidissement.

## Reprendre une configuration existante

Sur les canaux Kraken, « Comparer avec CAM » apparaît si l’inventaire retrouve dans le journal une courbe historique monotone sur la grille attendue de 20 à 100 °C par pas de 5 °C. Vérifie la date et les colonnes avant de charger cette proposition. Il s’agit d’une ancienne demande transmise au logiciel. Sa présence ne confirme ni la courbe actuelle, ni sa prise en compte par le matériel.

La proposition conserve les points de 20 à 45 °C dans les limites de l’éditeur et impose 100 % à partir de 50 °C. Les filtres logiciels sont remis à zéro. Le délai historique de CAM reste visible. Une seconde importation ne crée aucun doublon. « Annuler l’import » rétablit le brouillon précédent pendant cette visite de la page. Pour conserver ce retour, enregistre les réglages. Aucun fichier CAM n’est modifié.

Dans « Identifier ce ventilateur », indique le nom du groupe, le raccordement du moteur, le type PWM ou DC confirmé, le retour tachymétrique, le câblage des LED et le nombre connu de LED. Vérifie particulièrement un répartiteur avec un seul retour de vitesse et les groupes qui reproduisent le même signal. L’identification par hausse temporaire est indisponible tant que canal, commande antérieure et repli autonome ne sont pas prouvés.

La ROG STRIX B550-F GAMING présente trois prises de boîtier, une commande commune CPU_FAN et CPU_OPT et une prise AIO_PUMP. Les deux prises RGB 12 V et la prise ARGB 5 V sont distinctes des sorties moteur. [Manuel ASUS, pages 21 et 27 à 28 du PDF](https://dlcdnets.asus.com/pub/ASUS/mb/SocketAM4/ROG_STRIX_B550-F_GAMING/F16609_ROG_STRIX_B550-F_GAMING_UM_WEB.pdf#page=21)

## Protections et limites

Dans **Simulateur**, fais varier les trois températures ou choisis un incident. Les tr/min affichés dans ce mode sont des exemples fixes. La simulation montre l’effet de la courbe et les refus de commande. Elle ne modélise pas l’inertie physique d’un radiateur. Les seuils suivants sont des choix conservateurs de simulation. Ils ne constituent pas une calibration du matériel.

| Condition | Résultat dans l’aperçu |
|---|---|
| Plancher de courbe ou de vitesse fixe | 65 % pour la pompe Kraken, 30 % pour son canal de ventilation, 100 % pour la prise AIO inconnue, 40 % pour les autres |
| Liquide dès 50 °C, CPU ou GPU dès 85 °C | Estimation immédiate de 100 %, même en mode fixe |
| Mesure non datée, vieille de plus de 10 s, sonde requise absente | Suspension du calcul et oubli de la temporisation précédente |
| Pompe Kraken sous 400 tr/min ou groupe de ventilation sous 100 tr/min | Signalement et suspension de l’estimation sur les canaux concernés |
| Perte USB, commande refusée, arrêt brutal simulé | Maintien du propriétaire actuel sans prise de contrôle par Chroma |

**Conserve les outils actuels.** Le contrôle physique reste bloqué. Il manque la restauration vérifiée de la paire de courbes du Kraken, la preuve de réattribution à Q-Fan sur les sorties ASUS et la reprise autonome du GPU après arrêt brutal. Chroma n’a donc aucun état de commande à restituer. Conserve les profils d’origine de CAM, du constructeur de la carte graphique et du BIOS. Une future autorisation devra viser un canal identifié, avec limites vérifiées, reprise démontrée même après arrêt brutal et accord séparé pour le premier essai. La fermeture normale de l’interface ne suffit pas à prouver cette reprise.

## Le Kraken peut-il refroidir le PC sans CAM ?

**Le contrôleur X2 peut réguler la pompe et les ventilateurs raccordés en fonction du liquide. La sécurité d’un changement de courbes sur cet exemplaire reste à démontrer.** La régulation embarquée et la mise à jour des réglages présentent deux risques différents. Une courbe complète peut fonctionner après fermeture du programme. Une interruption pendant son transfert peut laisser une paire de courbes incomplètement modifiée.

NZXT confirme le contrôle intégré des ventilateurs sur la famille X2. Le guide liquidctl documente des courbes autonomes à partir du firmware 4 et leur maintien tant que l’appareil reste alimenté. Son pilote accepte également la version majeure 3. Chroma conserve le seuil documentaire plus prudent de 4. Ce seuil ne garantit ni la compatibilité d’une version particulière ni le maintien des réglages après perte d’alimentation. [Compatibilité NZXT](https://support.nzxt.com/hc/en-us/articles/48279216290843-How-do-I-control-the-fan-speed-on-my-Kraken-cooler), [guide liquidctl](https://github.com/liquidctl/liquidctl/blob/main/docs/kraken-x2-m2-guide.md) et [prise en charge des versions par le pilote](https://github.com/liquidctl/liquidctl/blob/main/liquidctl/driver/kraken2.py#L249-L251)

Le relevé [des profils et du journal de CAM](../evidence/inventory.json) indique Performance sur Liquide pour les deux canaux. Le journal fournit notamment des valeurs de 50 % pour la ventilation et de 70 % pour la pompe à 35 °C, puis 80 % et 90 % à 50 °C. La proposition Chroma impose 100 % aux deux canaux à partir de 50 °C. Ces différences sont intentionnelles. Les champs du mode fixe, les demandes consignées dans le journal et les tr/min mesurés sont trois informations distinctes. Le [relevé de capteurs initial](../evidence/sensors.json) n’a fourni ni la version ni les vitesses du Kraken pendant que l’accès CAM était réservé.

Le rapport spontané permet de suivre liquide et tr/min. Le pilote liquidctl en extrait aussi la version. Les sources consultées ne documentent ni une relecture des courbes actives après chaque changement, ni un mécanisme qui valide les deux tables en une seule opération. L’initialisation de référence peut réécrire les deux tables. Le module thermique de Chroma ne lance aucune initialisation et ne possède aucun accès HID. Le retour de pompe peut également être raccordé à la carte mère et doit alors être signalé comme doublon. [Rapport passif du pilote Linux](https://github.com/torvalds/linux/blob/master/drivers/hwmon/nzxt-kraken2.c) et [initialisation et capteurs de Kraken2](https://github.com/liquidctl/liquidctl/blob/main/liquidctl/driver/kraken2.py#L109-L140)

### Ce que vérifie la simulation

1. « Courbes embarquées du Kraken » exige deux profils valides sur Liquide et les quatre filtres logiciels à zéro. Les deux courbes utilisent la même grille de 36 températures, de 20 à 49 °C par pas d’un degré puis de 50 à 60 °C par pas de deux degrés. Les pourcentages sont interpolés et arrondis à l’entier le plus proche, vers le nombre pair en cas d’égalité. [Programmation des tables de référence](https://github.com/liquidctl/liquidctl/blob/main/liquidctl/driver/kraken2.py#L215-L230)
2. Le [simulateur Rust](../src/cooling/kraken.rs) prépare en mémoire 72 rapports de 65 octets. Il contrôle le canal, l’index, la température commune, la consigne et le remplissage de chaque rapport. Il refuse les commandes instantanées et les rapports lumineux. Les octets de commande restent internes.
3. Le modèle suppose que l’ancienne paire et la nouvelle partagent déjà cette grille et qu’un rapport accepté ne change qu’un seul point. Il simule d’abord les hausses en partant du point le plus chaud, puis les baisses en partant du point le plus froid. Chaque étape doit préserver des tables croissantes, les planchers et la protection à haute température. Cet ordre est une hypothèse logicielle à valider sur banc.
4. Le moteur examine les 73 points de coupure, du départ jusqu’au dernier rapport compris. Il teste la restitution de l’état initial en parcourant les changements à l’envers. Il évalue aussi les 72 erreurs où le dernier rapport a pu être accepté malgré une réponse manquante. Cette restitution simulée exige une liaison rétablie et un programme vivant.
5. Si le processus s’arrête brutalement ou si la connexion reste coupée, le simulateur n’exécute aucun retour logiciel. L’état interne peut rester hybride. Une simulation réussie certifie les calculs sous les hypothèses indiquées. Elle ne prouve aucune capacité de secours du firmware réel.

### Conditions avant un transfert de responsabilité

Il reste à confirmer l’identité exacte du périphérique, la version du firmware, le câblage, les limites constructeur, la fraîcheur des deux retours et de la sonde, ainsi que l’absence d’un autre gestionnaire. Il faut ensuite établir la paire initiale réelle ou une procédure de récupération vérifiée et démontrer sur banc le comportement du contrôleur en cas d’interruption USB, de perte du processus, de reprise et de remise sous tension. La validation doit couvrir les transferts partiels et le retour du refroidissement autonome sans dépendre de la fermeture normale de Windows. Un ancien profil CAM ou une case de confirmation ne remplace aucune de ces preuves.

## Commandes JSON

Depuis le dossier contenant `chroma-cli.exe`, exécuter dans PowerShell sous Windows. Les valeurs d’exemple sont fictives.

```powershell
.\chroma-cli.exe cooling.catalog
$profil = '{"channel":"cha1","preset":"balanced","source":"max"}' |
  .\chroma-cli.exe cooling.preset - | ConvertFrom-Json
$essai = @{
  profile = $profil
  sample = @{ cpu_temp = 48; gpu_temp = 46; age_ms = 0 }
}
$essai | ConvertTo-Json -Depth 10 | .\chroma-cli.exe cooling.simulate -
$essai.fault = 'crash'
$essai | ConvertTo-Json -Depth 10 | .\chroma-cli.exe cooling.simulate -
```

| Action | Données |
|---|---|
| `cooling.catalog` | Canaux théoriques, limites d’édition, raisons de verrouillage. Croiser cette liste avec l’inventaire réel. |
| `cooling.preset` | `channel`, éventuellement `preset` parmi `quiet`, `balanced`, `performance` et `source` parmi `liquid`, `cpu`, `gpu`, `max`. |
| `cooling.validate` | Objet `profile`. Le moteur refuse les valeurs hors plage, un axe de température invalide, une courbe décroissante ou des champs inconnus. |
| `cooling.preview` | `profile` et `sample` avec `age_ms` et températures en °C. Pour le Kraken, inclure `liquid_temp`, `pump_rpm` et, pour son groupe de ventilation, `fan_rpm`. Renvoyer le `state` reçu et les `seconds` écoulées au prochain calcul, uniquement pour une courbe inchangée. |
| `cooling.simulate` | Même format. Ajouter éventuellement `fault` parmi `missing`, `stale`, `usb`, `low_rpm`, `write`, `hot`, `crash`. |
| `cooling.kraken_plan` | Un profil `fan` sur `kraken_fan` et un profil `pump` sur `kraken_pump`. Paramètres optionnels de simulation ci-dessous. |
| `cooling.apply`, `cooling.identify`, `cooling.restore` | Refus explicite avec motif pour le `channel`. Aucun argument de confirmation n’autorise une écriture. |

### Simuler une coupure au milieu du transfert

```powershell
$ventilateurs = '{"channel":"kraken_fan","preset":"balanced"}' |
  .\chroma-cli.exe cooling.preset - | ConvertFrom-Json
$pompe = '{"channel":"kraken_pump","preset":"balanced"}' |
  .\chroma-cli.exe cooling.preset - | ConvertFrom-Json
$paire = @{ fan = $ventilateurs; pump = $pompe; fault = 'crash'; cut = 36 }
$plan = $paire | ConvertTo-Json -Depth 10 | .\chroma-cli.exe cooling.kraken_plan - | ConvertFrom-Json
$plan.simulation
$plan.simulation.incident
```

Le paramètre facultatif `recovery` accepte une seconde paire `{fan,pump}` soumise aux mêmes contrôles. Il décrit l’état de départ du **simulateur**. Sans ce paramètre, la simulation utilise deux tables fictives à 100 % (`synthetic_full_speed`). Cette référence ne représente aucun profil constructeur. Un profil de départ fourni par l’appelant est signalé par `supplied_drafts`.

Pour `usb` ou `crash`, `cut` indique le nombre de rapports déjà acceptés, de 0 à 72. Pour `write`, il doit rester un rapport susceptible d’échouer, donc la plage va de 0 à 71. La valeur par défaut est 36. Sans incident choisi, le balayage complet reste exécuté et `simulation.incident` vaut `null`.

- `rows` contient la paire demandée. `simulation.incident.rows` contient la paire simulée après l’incident et son éventuel retour.
- `simulation.mixed_cuts` compte les coupures où la paire diffère à la fois du départ et de la cible. `unrecoverable_cuts` compte toutes celles où l’état de départ n’est plus présent si aucun retour n’est possible, y compris après un transfert complet.
- `simulation.rollback_checks` et `lost_ack_checks` indiquent le nombre de restitutions simulées et de cas de réponse ambiguë. `roundtrip` ne concerne que le calcul en mémoire.
- `writable`, `sent`, `simulation.hardware_readback_verified` et `simulation.hardware_recovery_verified` restent faux, même si les deux brouillons sont identiques.
