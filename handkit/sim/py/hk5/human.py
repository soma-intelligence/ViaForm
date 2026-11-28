"""Human one-handed catch: the numbers the controller follows and the plots compare with.

Each entry: value or range, and the source. Numbers are quoted from the papers as known to the
simulation workstream; they were not re-read for this pass (no paper downloads), see README
"Not verified".
"""

HUMAN = {
    "visual_latency_ms": {
        "value": [30, 50],
        "note": "SPEC 4T range for visual tracking latency. Early visual cortex responds 40 to 70 ms after a stimulus (Schmolesky et al. 1998, J Neurophysiol 79:3272); on-line corrections of an interceptive hand movement start about 100 to 110 ms after a target perturbation (Brenner and Smeets 1997, J Mot Behav 29:297). The robot latency is randomised 20 to 60 ms (SPEC 4T).",
    },
    "predictive_interception": {
        "value": "hand moves to the predicted ball path and keeps correcting until about 50 to 100 ms before contact",
        "note": "Peper, Bootsma, Mestre and Bakker 1994 (J Exp Psychol HPP 20:591): hand velocity follows the lateral distance to the ball path (required velocity model); Montagne, Laurent, Durey and Bootsma 1999 (Exp Brain Res 129:87): continuous, prospective control of interception.",
    },
    "grip_aperture_ratio": {
        "value": [1.2, 1.5],
        "note": "Peak grip aperture about 1.2 to 1.5 ball diameters during the approach (SPEC 4T). Prehension: maximum grip aperture scales with object size, about 1.2 to 1.5 times the object width for 4 to 10 cm objects (Jeannerod 1984, J Mot Behav 16:235; Smeets and Brenner 1999, Motor Control 3:237); for catching, Savelsbergh, Whiting and Bootsma 1991 (J Exp Psychol HPP 17:315) report the hand opening tuned to ball size and its closing coupled to time to contact.",
    },
    "closure_onset_before_contact_ms": {
        "value": [30, 60],
        "note": "Finger flexion starts before the ball arrives: about 32 to 50 ms in Alderson, Sully and Sully 1974 (J Mot Behav 6:217, high-speed film of one-handed catches); 30 to 60 ms in SPEC 4T.",
    },
    "max_aperture_before_contact_ms": {
        "value": [100, 200],
        "note": "Peak aperture is reached about 100 to 200 ms before contact, then the hand closes (Alderson et al. 1974; Laurent, Montagne and Savelsbergh 1994, Exp Brain Res 101:314).",
    },
    "wrist_give": {
        "value": "the hand yields along the ball path at impact: about 20 to 60 mm over 50 to 100 ms with the wrist alone",
        "note": "Catching is a cushioning action: the arm and wrist are compliant at impact and the hand moves with the ball (Lacquaniti and Maioli 1989, J Neurosci 9:134, anticipatory and reflex stiffness changes when catching a falling ball; Lacquaniti, Borghese and Carrozzo 1991, ball catching impedance). The range given here is our scaling of the arm-level give to the wrist-only R5 hand (forearm fixed at the elbow); it is an assumption, not a measured human number.",
    },
    "hold": {
        "value": "firm grasp after contact, grip force rises within about 100 ms (Johansson and Westling 1984, Exp Brain Res 56:550, grip force scaled to load and friction)",
        "note": "Hold for at least 1 s is the SPEC 4T success criterion.",
    },
}
