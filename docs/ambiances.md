# Lumière réactive

Les deux mesures sont ponctuelles. Elles exigent une activation explicite de l’effet dans l’interface et ne sont pas exposées par la CLI. Le module ne crée aucun fichier, ne conserve aucune image ou piste audio et ne modifie aucun réglage Windows. Une mesure n’écrit aucune couleur sur le matériel.

**Son.** Le module demande le niveau de crête instantané de la sortie multimédia Windows par défaut. Cette valeur entre 0 et 1 donne une intensité pour un effet lumineux. Elle ne contient pas de son. Le périphérique utilisé peut être virtuel si Windows lui a confié la sortie. Le microphone, les volumes et les états muets ne sont pas touchés. [Référence Microsoft pour GetPeakValue](https://learn.microsoft.com/en-us/windows/win32/api/endpointvolume/nf-endpointvolume-iaudiometerinformation-getpeakvalue)

**Image.** Windows fournit les pixels de quatre lignes proches des bords de l’écran principal. Chroma calcule la moyenne de 124 échantillons, à environ 2,5 % des bords, puis libère aussitôt la mémoire graphique. Seule la couleur RVB résultante est transmise à l’interface. Les contenus protégés ou en plein écran exclusif peuvent donner du noir. Le HDR et le rendu du bureau peuvent modifier les couleurs observées. Cette fonction ne corrige jamais le rendu du moniteur. [Référence Microsoft pour StretchBlt](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/nf-wingdi-stretchblt)

Les tests automatisés portent sur le refus de lecture sans consentement et sur le calcul en mémoire de couleurs synthétiques. La mesure sur un flux ou un bureau réel reste à vérifier avec accord.
