# RustCore Chroma 1.0.0 · validation de la candidate

Essais isolés sur Windows x64 avec des périphériques fictifs. La qualification matérielle et la publication restent en attente.

## Défauts corrigés depuis la 0.3.21

| Gravité | Scénario et cause | Correction et contrôle |
|---|---|---|
| Majeure | Après remplacement d’un périphérique pendant un test de dix secondes, la restauration retrouvait la zone logique sans comparer l’interface USB. | Le moteur rapproche le chemin USB et, pour les sorties HID natives, le numéro de série disponible. Ces valeurs restent en mémoire pendant le test. Le test `rgb_test_guards_each_endpoint_across_disconnects` vérifie les refus et l’indépendance des zones. |
| Majeure | Un envoi différé ou une réponse tardive pouvait viser une zone réattribuée. Un retour incomplet pouvait valider à tort un envoi ou une restauration. | L’éditeur invalide les opérations périmées après actualisation et contrôle les réponses par zone. Les tests de `tests/access.cjs` couvrent un changement pendant Aura, une déconnexion, les doublons, les erreurs et les couleurs incohérentes. |
| Modérée | En aperçu, le retour anticipé avant l’enregistrement pouvait perdre la dernière modification. L’éditeur proposait aussi des commandes matérielles indisponibles. | L’aperçu enregistre la scène localement et présente la demande d’accès. Deux modifications rapprochées produisent une sauvegarde contenant la dernière couleur et aucun envoi lumineux dans le test. |
| Modérée | Le filtrage des mesures manquantes reliait artificiellement deux segments de courbe. | Le bandeau repart de la dernière série continue. Le test `tests/performance.cjs` vérifie une perte de sonde, la reprise et un changement d’heure. |

## Rendus et mesures

Le script `tests/preview-render.cjs` compose la page d’accueil hors écran, hors réseau et sans contrôleur. Vérification des largeurs 800, 920, 1 080 et 1 360 en clair et sombre, sans débordement horizontal des éléments contrôlés. Les impressions à 800 et 1 360 utilisent la même nouvelle icône avant et après pour isoler l’évolution de l’interface.

Le scénario `node tests/performance.cjs --compare <ancien-app.js>` compare deux révisions locales de confiance dans un processus Node avec jsdom. Pour chaque révision et chaque scénario, deux séries de chauffe puis dix séries de 120 actualisations du bandeau, en alternant l’ordre des versions. Les mesures portent sur le calcul et la mise à jour du DOM en mémoire.

| 1 200 actualisations par cas | Médiane avant | Médiane après | 95ᵉ centile avant | 95ᵉ centile après |
|---|---:|---:|---:|---:|
| Mesures complètes | 147 µs | 106 µs | 240 µs | 194 µs |
| Deux mesures absentes une fois sur huit | 138 µs | 111 µs | 300 µs | 253 µs |

Les quatre tracés partagent les abscisses et évitent plusieurs tableaux temporaires. La charge des compilations concurrentes peut faire varier ces résultats. L’essai exclut la peinture WebView2 et les communications avec les sondes.

## À vérifier avant diffusion

Un appareil identique rebranché sur le même chemin sans numéro de série distinct peut rester indétectable. Sur banc dédié, vérifier le changement d’appareil, la veille, les permissions séparées et le retour au contrôle constructeur. Contrôler physiquement les deux canaux du Kraken sous surveillance indépendante. Mesurer aussi le démarrage, la mémoire et le CPU au repos et en activité. Tester sur poste jetable l’installation du MSI signé et horodaté, la migration et la récupération après interruption.
