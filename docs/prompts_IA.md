# Commandes utilisées pour créer le programme

**Date :** 27 décembre 2026  
**LLM :** Claude Opus 5.6 (Claude Code, application de bureau)

*Note : le Prompt 1 intègre les réponses de l'auteur aux questions de l'assistant (filtre par date, dossier lu, rangement, doublons) et deux modifications demandées ensuite (retrait de la ligne de commande, test périodique des deux premières étapes). Les prompts qui n'ont servi qu'à lancer le programme ou à débloquer une situation ne sont pas recensés.*

---

## Prompt 1

> Nous allons travailler sur une nouvelle application nommée DCIMcopy, dans le dossier DCIMcopy.
>
> Travailler en Rust 2024.
>
> Crée l'application suivante, qui constituera le projet DCIMcopy.
>
> La fenêtre principale est une boîte de dialogue, avec les éléments suivants :
>
> * Une explication en 1 ligne expliquant ce que fait l'application.
> * Une "barre de progression" indiquant l'avancement parmi les étapes suivantes :
>    * Smartphone Android détecté
>       * Tant que le Smartphone n'est pas détecté, la "partie principale" contient l'illustration aide_connect_usb.png
>    * Accès ok au stockage du Smartphone Android
>       * Tant que le Smartphone n'est pas détecté, la "partie principale" contient l'illustration aide_access_fichier.png
>    * Accès ok au dossier DCIM du Smartphone Android
>       * Tant que le dossier DCIM n'est pas détecté, la "partie principale" contient l'illustration aide_access_DCIM.png
>    * Choix ok de la destination et des options
>       * Contenu de cet écran expliqué plus loin.
>    * Choix ok des photos à copier
>       * Contenu de cet écran expliqué plus loin.
>    * Sur les 2 premières étapes, refait périodiquement le test.
> * Une "partie principale" contenant les informations indiquées ailleurs.
>
> Ecran "Choix de la destination et des options"
>
> * Contient un champ destination : de type "nom de dossier". Un bouton "..." permet d'ouvrir un sélecteur de dossier, permettant de choisir la destination.
> * un bouton "options avancées", affichant les choix suivants :
>    * Bouton radio action :
>       * Copier vers PC et supprimer du smartphone (défaut)
>       * Copier vers PC et conserver sur smartphone
>       * Copier vers PC et déplacer vers DCIM/OLD sur le smartphone
>    * Dossier du smartphone : uniquement DCIM/Camera sauf OLD. Une option avancée permet de choisir un autre dossier.
>    * Rangement : une option avancée permet de choisir "Directement dans le dossier" (défaut), "Dans des dossiers par année", "Dans des dossiers par année et des sous-dossiers par mois".
> * Un bouton Suivant pour passer à la suite
>
> Ecran "Choix ok des photos à copier"
>
> * Contient un outil permettant d'établir un filtre de sélection des fichiers trouvés dans le dossier du smartphone (ignorer les sous-dossiers).
> * favoriser la sélection de tout, puis d'années entières, puis de mois, puis de journées.
>    * La façon dont Excel permet de poser des filtres sur des champs de type date me plait bien : arbre à cocher.
> * Un bouton Suivant pour passer à la suite
>    * Une fois cliqué, le traitement se lance. Afficher de manière adaptée :
>       * Une barre d'évolution basée sur le nombre de fichiers
>       * Le nombre de fichier restant
>       * Le nombre de fichiers total à traiter
>       * Le débit dans l'unité la plus adaptée
>       * Un graphique de l'historique du débit.
> * Si un fichier du même nom existe déjà dans la destination : comparer le contenu.
>
> Organiser le projet afin d'envisager l'internationalisation de l'interface. Pour commencer, prépare les traductions en Français, Anglais, Allemand, Espagnol, Italien, Ukrainien et Portugais.
>
> Cette application est destinée à des GUI-Users : pas de mode CLI.
>
> Utilise les bibliothèques et frameworks adaptés à créer une application Windows avec le moins de dépendances possibles.
>
> Poses-moi des questions pour préciser des points mal exprimés si nécessaire.
>
> Pour l'icone du programme et les illustrations, place des images placeholder vides, je les remplacerais plus tard.

* **Résultat :** L'application complète, avec une seule dépendance directe (`windows`). La détection du smartphone a été validée par l'auteur.

---

## Prompt 2

> J'ai mis en place les illustrations et l'icone. Recompile.

* **Résultat :** `DCIMcopy.exe`, avec les images de l'auteur intégrées.

---

## Prompt 3

> Ajoute une première partie au fichier README, plus orientée utilisateur, sans rentrer dans les options avancées. Ajoute une saisie d'écran.

* **Résultat :** `README.md` complété et `docs/capture.png`.

---

## Prompt 4

> Crée un fichier docs/prompts_IA.md résumant cette session de travail, sur le modèle de https://github.com/ju-git/Ycopy/blob/main/doc/AI_Prompts.French.md
>
> Garde principalement mes textes sans modification, mais intègre les modifications minimes directement dans mon prompt initial.
>
> Donne peu d'informations sur ce qui a été produit en retour.

* **Résultat :** Ce fichier.
