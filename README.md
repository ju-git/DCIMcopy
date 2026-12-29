# DCIMcopy

DCIMcopy copie les photos et vidéos de votre smartphone Android vers votre PC
Windows, puis libère de la place sur le smartphone.

Application faite pour ma mère.


![Les étapes de DCIMcopy, du branchement à la fin du transfert](docs/screenshot_anim.png)

## Utilisation

Il n'y a rien à installer : ouvrez `DCIMcopy.exe` et laissez-vous guider. La
barre en haut de la fenêtre indique où vous en êtes.

1. **Branchez le smartphone** au PC avec un câble USB.
2. **Autorisez l'accès aux fichiers** : déverrouillez le smartphone, puis
   choisissez « Transfert de fichiers » dans la notification USB. L'application
   détecte le changement et passe seule à la suite.
3. **Choisissez le dossier de destination** sur le PC avec le bouton « ... »,
   puis cliquez sur « Suivant ».
4. **Choisissez les photos** : tout est coché au départ. Décochez les années,
   les mois ou les jours à laisser de côté.
5. **Cliquez sur « Suivant »** pour lancer la copie. Ne débranchez pas le
   smartphone avant la fin.

> **Attention :** par défaut, les photos copiées sont supprimées du smartphone.
> Chacune ne l'est qu'une fois sa copie enregistrée sur le PC et sa taille
> contrôlée. Pour les garder aussi sur le smartphone, changez l'action dans
> « Options avancées », à l'étape 3.

Vous pouvez relancer une copie vers le même dossier : une photo déjà présente
n'y est pas dupliquée. Si la copie est interrompue, les photos qui n'ont pas
encore été copiées restent sur le smartphone.

L'application est disponible en français, anglais, allemand, espagnol, italien,
ukrainien et portugais. Elle suit la langue de Windows.

---

# Partie technique

## Compilation

    cargo build --release

L'exécutable est `target/release/DCIMcopy.exe`. Le paramètre `--lang fr` force
une langue (`en`, `fr`, `de`, `es`, `it`, `uk`, `pt`).

## Organisation

- `src/core` : détection, sélection par date, copie (sans interface)
- `src/gui` : boîte de dialogue Win32 et thread de travail
- `src/bin` : l'exécutable
- `src/i18n.rs`, `locales/*.lang` : traductions, contrôlées à la compilation
- `assets` : icône et illustrations, intégrées à la compilation

Pour changer une image de `assets`, remplacez-la sous le même nom puis recompilez.
Illustrations : PNG, 1496 × 660 conseillé.

## Choix de conception

- Source : `DCIM/Camera` sans ses sous-dossiers ; un autre dossier du smartphone
  peut être choisi, sauf `DCIM/COPIED_TO_PC`, qui reçoit les photos déplacées.
- Connexion : certains smartphones coupent puis rétablissent l'USB à l'activation
  du transfert de fichiers. Une étape validée n'est perdue qu'après 8 secondes.
- Explorateur : la fenêtre ouverte par Windows à la connexion du smartphone est
  fermée ; celles qui étaient déjà ouvertes ne le sont pas.
- Date : lue dans le nom du fichier, sinon date de modification du smartphone.
- Même nom et même contenu : considéré comme déjà copié. Contenu différent :
  copié sous `nom (2).ext`.
- Un original n'est touché qu'après écriture de la copie et contrôle de sa taille.
