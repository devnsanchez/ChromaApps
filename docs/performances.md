# Performances de RustCore Chroma

## Moniteur de la version 0.3.17

Le moniteur conserve son graphique SVG, ses axes et ses repères entre deux relevés. Le texte des alertes change uniquement quand une information évolue. L’exploration du graphique réutilise les points du tracé affiché. La sélection initiale tient compte des configurations sans sonde GPU. Une correction de l’horloge vers le passé ouvre un nouveau segment sur les courbes et préserve le relevé complet pour le CSV.

Pour contrôler ces changements, la comparaison associe la révision `bae8ee8` et la 0.3.17 dans le même processus Node 24, sous Windows x64, avec jsdom 26 en mémoire. La série utilise 1 200 relevés synthétiques et cinq sondes disponibles parmi les 21. Les températures CPU et GPU, la charge CPU, la mémoire occupée et le taux de remplissage RAM sont renseignés. Les deux versions alternent en premier sur 120 mises à jour, dont 20 de chauffe. Les chemins SVG de la courbe GPU correspondent à chaque étape.

| Mesure par mise à jour | 0.3.16 | 0.3.17 |
|---|---:|---:|
| Temps CPU moyen, intervalle de 3 s | 3,73 ms | 1,57 ms |
| Durée médiane, intervalle de 3 s | 4,76 ms | 1,85 ms |
| 95e / 99e centiles, intervalle de 3 s | 100,30 / 202,26 ms | 76,44 / 133,29 ms |
| Temps CPU moyen, intervalle de 250 ms | 7,65 ms | 5,76 ms |
| Durée médiane, intervalle de 250 ms | 8,95 ms | 5,98 ms |
| 95e / 99e centiles, intervalle de 250 ms | 99,91 / 171,45 ms | 97,40 / 126,91 ms |
| Remplacements du graphique sur 120 relevés par série | 120 | 0 |
| Remplacements du statut d’alerte inchangé sur 120 relevés par série | 120 | 0 |

Les autres compilations sur la machine peuvent allonger les durées. Les compteurs de remplacement sont vérifiés par `node --test tests/monitor-perf.cjs`. Le scénario `--bench` ci-dessous contrôle séparément les 21 sondes complètes. Les mesures excluent le dessin WebView2 et la communication avec le matériel. Aucune migration des préférences ou des profils n’est nécessaire entre les deux versions.

## Périmètre du 29 décembre 2026

La comparaison porte sur les sources locales 0.3.14 avant optimisation et les fonctions optimisées de la 0.3.15, reprises dans la 0.3.16. La base comprenait déjà des modifications du refroidissement. Les compteurs ci-dessous portent sur les fonctions testées en isolation. La consommation totale de la version installée et les temps de rendu de WebView2 restent à mesurer.

Les essais utilisent Windows x64, un Ryzen 5 5600X, Rust 1.101.0, Node 24.22.3 et jsdom 26.1.0. Le DOM est en mémoire. Les relevés, les appels aux périphériques et les horloges de planification sont simulés. Aucun événement de saisie n’est nécessaire.

## Travail évité

| Scénario | Avant | Après |
| --- | ---: | ---: |
| Appels périodiques de détection sur 180 s, fenêtre masquée, envois automatiques désactivés | 24 | 0 |
| Même séquence avec la fenêtre principale visible | 24 | 21 |
| Dont contrôles RGB en fenêtre principale | 12 | 9 |
| Inventaires complets en fenêtre principale | 3 | 3 |
| Remplacements du premier bouton sur 120 mises à jour des jauges, par mode | 120 | 0 |
| Appels de rendu sur 100 échéances de 66 ms, calque en pause, éclairage coupé ou document masqué | 100 | 0 |
| Mélanges de couleurs pour une zone couverte par 20 calques superposés | 20 | 1 |
| Lectures de l’historique par tracé du tableau et du graphique | 2 | 1 |
| Calculs d’abscisse pour les 21 mini-courbes de 1 200 points complets | 25 200 | 1 200 |
| Taille JSON de 1 200 relevés fictifs en ASCII | 366 001 octets | 111 601 octets |
| Allocations et réallocations pour extraire les produits Razer de 100 chemins HID simulés | 303 | 3 |
| Appels NVIDIA du contrôleur thermique par cycle avec deux ventilateurs, obtention du périphérique incluse | 12 | 2 |

Le scénario masqué mesure seulement les appels de la vérification périodique des appareils. Les sondes, la détection passive des interfaces HID et les sessions de régulation continuent. L’interface récupère l’inventaire différé à la reprise dès qu’elle est disponible. Les envois automatiques autorisés conservent leurs vérifications.

L’historique conserve les nombres utilisés par les courbes et le CSV. Le dernier relevé conserve également les diagnostics et les profils. Les mesures manquantes laissent des interruptions dans les courbes. La taille JSON sert à comparer les données conservées et ne mesure pas directement la mémoire de la machine virtuelle.

Le processus de régulation conserve une lecture indépendante et fraîche de la température GPU. La télémétrie principale et les demandes de vérification ou d’application conservent le bilan complet. Les compteurs NVIDIA proviennent d’une bibliothèque simulée. La mesure HID utilise un allocateur instrumenté, avec 10 % de chemins Razer et une comparaison du décodage des 65 536 identifiants possibles.

Le démarrage utilise un document HTML assemblé à la compilation. Le chargement initial et la création d’une sauvegarde précédente lisent chacun une seule fois le fichier de réglages valide. Les octets archivés sont ceux qui ont été validés. Les tests comparent le document intégré à ses sources et vérifient l’encodage des réponses JSON.

## Temps de calcul du moniteur

Les essais appariés comparent 100 mises à jour après 20 tours de chauffe dans le même processus Node. L’ordre avant/après alterne. Le scénario courant montre les cinq dernières minutes avec un relevé toutes les trois secondes. Le scénario dense utilise un intervalle synthétique de 250 ms pour afficher les 1 200 points à la fois. Les 21 tracés SVG ont été comparés point par point.

| Temps CPU moyen du processus Node par mise à jour | Avant | Après |
| --- | ---: | ---: |
| Fenêtre de 5 minutes à intervalle de 3 s | 31,70 ms | 5,79 ms |
| Fenêtre de 5 minutes à intervalle de 250 ms | 57,09 ms | 15,57 ms |

Plusieurs compilations partageaient la machine. Les durées écoulées variaient fortement. Pour le scénario courant, les centiles 50, 95 et 99 sont passés de 48,7 / 1 057,6 / 1 350,1 ms à 6,0 / 250,0 / 765,0 ms. Pour le scénario dense, ils sont passés de 141,4 / 851,3 / 1 161,6 ms à 20,0 / 271,9 / 514,0 ms. Les compteurs de travail et les comparaisons de résultats servent de critères de régression. Aucun seuil de temps n’est imposé sur une machine partagée.

## Validation de la 0.3.16

Sur la version intégrée, 166 tests Rust et 47 tests d’interface ont réussi. Deux tests Rust sont ignorés par défaut car ils demandent une archive de référence ou un Kraken. Le test `cli_contract` est exclu de cette passe pour éviter de lancer directement la CLI de l’application. Les vérifications supplémentaires du passage entre fenêtre complète, mini-moniteur et mode masqué ont réussi.

Le MSI x64 a été extrait sans installation. Ses deux exécutables correspondent aux fichiers de compilation. L’interface embarquée correspond aux sources et le modèle ASUS contient le relais 0.3.16 avec ses trois entrées de permissions neutres. La vérification ne couvre pas les changements de couleur ou de vitesse sur les appareils physiques.

## Reproduire les tests sans matériel

Depuis le dépôt, avec jsdom 26 accessible à Node, lancer les commandes suivantes. Le chemin de modules indiqué correspond à l’installation locale utilisée pendant les essais.

```powershell
$env:NODE_PATH = (Resolve-Path 'target/cooling-dom/node_modules').Path
node --test --test-concurrency=1 tests/access.cjs tests/discovery.cjs tests/window.cjs tests/cooling-dom.cjs tests/idle.cjs tests/performance.cjs tests/monitor-perf.cjs
node tests/monitor-perf.cjs --bench
cargo test --locked --lib --bins --test flows -- --skip cli_contract
cargo clippy --locked --all-targets -- -D warnings
```

Le mode `--bench` mesure la version présente dans le dépôt. Pour comparer une révision locale de l’éditeur, `CHROMA_APP_JS` accepte le chemin d’un ancien `ui/app.js` dans les tests `idle.cjs` et `performance.cjs`. Les contrôles d’identité des appareils et les limites de refroidissement restent indépendants des optimisations graphiques.

Pour isoler une régression, comparer séparément les changements de l’éditeur, du moniteur, du chargement des réglages et de la télémétrie à la base locale conservée. Ne pas remplacer les profils de l’utilisateur. Le retour à la version précédente ne nécessite aucune conversion des préférences.
