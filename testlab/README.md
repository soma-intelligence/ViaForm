# viaform-testlab

Boucle réel-virtuel 1 de ViaForm pro : on tape la pièce, l'enregistrement donne les fréquences
propres et l'amortissement, et ces mesures recalent le modèle. Étapes E1 et E2 de la conception
`docs/research/real-virtual/1-test-recale-simulation.md`, côté cœur Rust. Licence MIT OR Apache-2.0.

## Modules

- `signal` (E1) : lecture WAV (PCM 8, 16, 24, 32 bits, float 32 et 64, `WAVE_FORMAT_EXTENSIBLE`),
  détection des coups sur l'enveloppe, rejet des coups saturés, rebondis, trop courts ou trop
  faibles, fenêtres (rectangulaire, Hann, Hamming, Blackman-Harris, exponentielle avec
  correction de l'amortissement), FFT (`rustfft`), pics et largeur à mi-puissance, puis
  ajustement temporel de sinusoïdes amorties (projection variable + Levenberg-Marquardt).
  Les modes sont appariés d'un coup à l'autre, moyennés, et leur dispersion donne une
  incertitude de type A. Un coup suspect de rebond est réajusté : si le modèle de décroissance
  libre l'explique jusqu'au bruit, ce sont deux modes proches qui battent et le coup est gardé.
- `update` (E2) : recalage par moindres carrés pondérés `(y_calc - y_mes) / sigma`,
  Levenberg-Marquardt en espace log pour les paramètres positifs, a priori gaussiens optionnels,
  approximation de Laplace `(JᵀJ)⁻¹` : écart type, intervalle à 95 %, corrélations, paramètres
  identifiables ou non. Le modèle est derrière le trait `ForwardModel` (paramètres vers
  fréquences et flèches). Modèle intégré : `BeamModel`, barreau rectangulaire Euler-Bernoulli ou
  Timoshenko (racines exactes du déterminant aux limites), flexion dans l'épaisseur et dans la
  largeur, torsion de Saint-Venant, appuis libre-libre, console, appuis simples, flèche sous
  charge ponctuelle. Paramètres `e_gpa` et `g_gpa` (sinon `E / (2 (1 + nu))`).
- `astm` : formule ASTM E1876 (barreau, premier mode de flexion, facteur `T1`), en contrôle
  indépendant du recalage.
- `record` : enregistrements `viaform.measure/1` `modal_test` et `deflection_test`, validés.
- `commands` + `schema` : commandes JSON avec schéma JSON d'entrée et de sortie. L'entrée est
  vérifiée contre le schéma publié avant tout calcul, l'erreur donne le chemin du champ.

## Commandes

| Commande | Entrée | Sortie |
|---|---|---|
| `test.ingest` | `{wav, channel?, detect?}` | `{session_id, source, hits[], hits_kept, hits_rejected, noise_dbfs, warnings}` |
| `test.identify` | `{wav, channel?, method: fit\|half_power, band_hz?, ...}` | `{modes[], quality, warnings, hits[], per_hit[], spectrum?}` |
| `test.calibrate` | `{model: {type: beam, ...}, params[], modes[], deflections[]}` | `{params[], cov, corr, residuals[], chi2, dof, astm_e1876, calibration_id, ...}` |
| `test.apply` | `{calibration, name, scope?, body?, modulus_kind?}` | `{material, undo}` |
| `test.record` | `{kind: modal_test\|deflection_test, created_utc, project, revision, ...}` | `{record, fingerprint}` |

Les modes de `test.identify` passent tels quels dans `test.calibrate`. `commands::schema(id)`
et `testlab schema` donnent les schémas.

## CLI de démonstration

```sh
cargo run --release --bin testlab -- synth /tmp/bar.wav          # barreau alu 100 x 20 x 5 mm, 30 dB
cargo run --release --bin testlab -- identify /tmp/bar.wav
cargo run --release --bin testlab -- calibrate /tmp/bar.wav --support free \
    --length 100 --width 20 --thickness 5 --mass 27
cargo run --release --bin testlab -- run test.calibrate requete.json
```

## Tests (critères de fin E1 et E2)

- 3 modes, bruit 30 dB, 5 coups, 4 tirages : fréquences à 0,2 %, ζ à 20 % (mesuré : écarts
  de l'ordre de 0,01 % et 1 %), demi-puissance en contrôle (ζ à 30 %), un seul coup, formats WAV,
  saturation et rebond rejetés, battements de modes proches gardés, déterminisme.
- Vérité synthétique : E et G d'un barreau imprimé retrouvés à 0,5 % depuis 3 flexions et
  2 torsions ; σ de Laplace égal à la forme fermée `σE/E = 2 σf/f` ; G non identifiable signalé,
  puis tenu par un a priori ; console modale + flèche conjointe.
- Barreau aluminium 100 x 20 x 5 mm, 27 g, E = 69 GPa : le premier mode Timoshenko passé dans
  la formule ASTM E1876 redonne E à 0,2 % ; de bout en bout depuis l'audio, E à 0,5 % et ASTM
  à 0,5 % du recalage.

`cargo test` et `cargo clippy --all-targets` dans `testlab/`.

## Limites

- Aucune vraie mesure encore : la règle acier (E1) et le barreau tapé (E2) restent à faire.
- L'incertitude de E ne couvre que les fréquences ; masse et cotes ne sont pas propagées.
- Modes à moins de 1 à 3 % l'un de l'autre : fusionnés en un seul mode plus amorti.
- Pas de plaque ; le solveur modal voxel de `generative/` se branchera derrière `ForwardModel`.
- Timoshenko sous la fréquence de coupure seulement ; torsion sans gauchissement.
- Commandes sans état : le chemin du WAV est redonné ; stockage `.viaform`, FLAC et tâches
  longues relèvent du cœur.
- Module dynamique : pour un polymère il dépasse le module statique (avertissement dans
  `test.apply`).
