MEEDYASUITE-CORE — SHARED MULTI-SOURCE MEDIA TIMELINE ALIGNMENT ENGINE
=====================================================================

PROJECT
=======

Repository:
    MWBMPartners/MeedyaSuite-core

Canonical repository URL:
    https://github.com/MWBMPartners/MeedyaSuite-core

CURRENT AUTHORITATIVE WORKING BRANCH FOR THIS TASK:
    feature/work-in-progress

Related downstream consumer:
    MWBMPartners/MeedyaConverter

Related repository URL:
    https://github.com/MWBMPartners/MeedyaConverter

Current MeedyaConverter working branch:
    wip/alpha-consolidation


=====================================================================
0. CRITICAL REPOSITORY / BRANCH REQUIREMENT
=====================================================================

IMPORTANT:

The GitHub default branch is currently:

    main

BUT `main` is significantly behind the project's current development state.

For this task, DO NOT use `main` as the basis for:

- architecture analysis
- implementation
- code searches intended to determine current behaviour
- new branches
- commits
- tests
- API decisions
- integration assumptions

The authoritative current MeedyaSuite-core development branch is:

    feature/work-in-progress


BEFORE doing any substantive analysis or implementation:

1. Fetch/update repository references.

2. Confirm that this branch exists:

       feature/work-in-progress

3. Check out / use:

       feature/work-in-progress

4. Confirm the current HEAD commit.

5. Ensure all architectural analysis is based on this branch.

6. Inspect repository-local development instructions and branch conventions.

7. Do not assume that behaviour visible only on `main` represents the current
   project.

DO NOT:

- silently work from `main`
- create the feature from `main`
- reset the working branch to `main`
- rebase the working branch onto `main` merely because `main` is default
- merge `main` into the working branch merely because it is default
- discard work already present on `feature/work-in-progress`

unless explicitly instructed to do so.

If the named branch cannot be found or checked out:

    STOP implementation and report the issue.

Do not fall back to `main`.

The branch name supplied in this prompt takes precedence over GitHub's default
branch for this task.


=====================================================================
1. FEATURE
=====================================================================

Design and implement the reusable media timeline intelligence required for:

- automatic source alignment
- existing content-based offset detection
- drift detection
- FPS/timebase reconciliation
- exact rational timeline mapping
- multi-anchor fitting
- residual analysis
- change-point/edit detection
- piecewise timeline mapping
- reusable source-to-reference synchronisation

This functionality should become the shared alignment foundation consumed by
MeedyaConverter and potentially other MeedyaSuite applications.


=====================================================================
2. THIS EXTENDS EXISTING ALIGNMENT WORK
=====================================================================

This feature is an ENHANCEMENT to existing Meedya synchronisation design.

DO NOT replace, discard, bypass, simplify or regress existing rules for:

- automatic content-based offset detection
- audio waveform/content correlation
- video/frame matching
- subtitle/content matching
- anchor generation
- source matching
- existing drift analysis
- confidence scoring
- manual alignment
- fallback behaviour

FPS/timebase analysis is an ADDITIONAL evidence layer.

The desired system combines:

    EXISTING CONTENT ANALYSIS
        +
    AUTOMATIC OFFSET DETECTION
        +
    FPS/TIMEBASE ANALYSIS
        +
    EXACT RATIONAL TIMELINE MATHEMATICS
        +
    MULTI-ANCHOR DRIFT FITTING
        +
    RESIDUAL ANALYSIS
        +
    CHANGE-POINT DETECTION
        +
    PIECEWISE MAPPINGS


=====================================================================
3. CROSS-PROJECT RESPONSIBILITY
=====================================================================

MeedyaSuite-core should answer:

    "What is the relationship between timeline B and timeline A?"


MeedyaConverter should later answer:

    "How do we safely realise that relationship using these selected tracks,
     codecs and output container?"


Preferred architecture:

                           MeedyaSuite-core
                                  |
                +-----------------+-----------------+
                |                                   |
        Content Analysis                     Timeline Analysis
        ----------------                     -----------------
        audio matching                       FPS/timebases
        waveform correlation                 rational arithmetic
        fingerprints                         PTS analysis
        frame matching                       drift fitting
        scene matching                       residual analysis
        subtitle matching                    change-point detection
        anchor generation                    piecewise mapping
        confidence scoring                   transform composition
                |                                   |
                +-----------------+-----------------+
                                  |
                           AlignmentMapping
                                  |
                         Tref = F(Tsource)
                                  |
                                  v
                           MeedyaConverter


If MeedyaConverter is available during planning, inspect:

    repository:
        https://github.com/MWBMPartners/MeedyaConverter

    branch:
        wip/alpha-consolidation

READ-ONLY where useful.

Do NOT inspect obsolete `main` and assume it represents current Converter
architecture.

Do NOT implement dependent MeedyaConverter changes as part of this Core task
unless explicitly instructed separately.


=====================================================================
4. CORE MATHEMATICAL MODEL
=====================================================================

The foundational abstraction is:

    T_reference = F(T_source)


Do NOT architect the system fundamentally around:

    "convert FPS A into FPS B"


FPS is one possible explanation for a timeline relationship.


=====================================================================
5. AFFINE MODEL
=====================================================================

For the common offset + linear-drift case:

    T_reference =
        O +
        (S × T_source)


where:

    O = fixed/source alignment offset
    S = timeline scale


Special cases:

Identity:

    O = 0
    S = 1


Offset only:

    S = 1

    T_reference =
        O + T_source


Drift only:

    O = 0

    T_reference =
        S × T_source


Offset + drift:

    T_reference =
        O +
        S × T_source


Offset and scale MUST remain independently represented.


=====================================================================
6. CONTENT-BASED OFFSET DETECTION REMAINS FUNDAMENTAL
=====================================================================

Existing Meedya planning calls for finding the initial source offset through
actual media content wherever possible.

Preserve and reuse existing mechanisms.

Potential evidence includes:


AUDIO
-----

- waveform correlation
- cross-correlation
- spectral matching
- audio fingerprints
- transient matching
- dialogue/content matching


VIDEO
-----

- perceptual frame matching
- frame fingerprints/hashes
- scene matching
- scene-cut matching
- distinctive-frame matching


SUBTITLES
---------

- dialogue/text matching
- cue-sequence matching
- subtitle-event correspondence


STRUCTURAL
----------

- chapter correspondence
- scene boundaries
- timecodes
- other existing evidence


Content correspondence establishes:

    "these timestamps refer to the same event"


=====================================================================
7. OFFSET AND SCALE ARE SEPARATE
=====================================================================

Given:

    source event:
        S1

    reference event:
        R1


simple initial estimate:

    O_initial =
        R1 - S1


But after scale S is known:

    O =
        R1 -
        (S × S1)


This distinction must be explicit.

A known FPS relationship never implies zero initial offset.


=====================================================================
8. DERIVE SCALE FROM CONTENT ANCHORS
=====================================================================

Given:

SOURCE:
    S1
    S2

REFERENCE:
    R1
    R2


derive:

    S =
        (R2 - R1)
        /
        (S2 - S1)


then:

    O =
        R1 -
        (S × S1)


Therefore:

    T_reference =
        O +
        (S × T_source)


Make this a foundational reusable Core operation.


=====================================================================
9. MULTI-ANCHOR FITTING
=====================================================================

Two anchors define a candidate line.

Prefer 3+ anchors for verification.

Try to distribute anchors throughout the programme:

- beginning
- ~25%
- ~50%
- ~75%
- near end

or select more distinctive automatically detected events.


For anchor i:

    predicted_reference_i =
        O +
        S × source_i


Residual:

    E_i =
        observed_reference_i
        -
        predicted_reference_i


Additional anchors determine whether the affine model genuinely fits.


=====================================================================
10. ROBUST FITTING
=====================================================================

For multiple anchors consider:

- weighted least squares
- robust regression
- RANSAC-style fitting
- median/robust estimators
- confidence-weighted fitting


Protect against:

- false audio matches
- repeated music
- repeated dialogue
- repeated scenes
- logos
- black frames
- recurring title cards
- repetitive subtitles


=====================================================================
11. FPS / TIMEBASE ANALYSIS
=====================================================================

Analyse where available:

- exact frame rate
- nominal frame rate
- average frame rate
- CFR/VFR
- stream timebase
- PTS
- DTS where useful
- frame duration
- frame count
- stream start
- stream duration
- edit lists
- codec delay
- audio priming/padding


These generate hypotheses.

They must not automatically override content evidence.


=====================================================================
12. EXACT RATIONAL RELATIONSHIPS
=====================================================================

Important example:

SOURCE:
    24/1

REFERENCE:
    24000/1001


candidate scale:

    24 / (24000/1001)

    =
    1001/1000


Therefore:

    T_reference =
        O +
        (1001/1000 × T_source)


Reverse:

    24000/1001 -> 24

uses:

    1000/1001


Prefer exact values:

    24000/1001
    1001/1000

rather than only:

    23.976
    1.001


=====================================================================
13. FPS IS A HYPOTHESIS, NOT PROOF
=====================================================================

DO NOT implement:

    if source == 24
    and reference == 23.976:
        use 1.001


Instead:

    metadata
        ↓
    candidate rational relationship
        ↓
    content anchors
        ↓
    measured relationship
        ↓
    residual validation
        ↓
    accept/reject


If measured:

    1.00099994

and evidence strongly supports:

    1001/1000

prefer the exact relationship over measurement noise.


=====================================================================
14. COMMON RATES
=====================================================================

Support analysis involving at least:

    24000/1001
    24
    25

    30000/1001
    30

    50

    60000/1001
    60


Do not assume every frame-rate difference means programme-speed conversion.


=====================================================================
15. VFR
=====================================================================

For VFR do NOT use reported minimum/maximum FPS as global stretch factors.

Example:

    nominal:
        24.000

    minimum:
        23.810

    maximum:
        24.390


Instead use:

- actual PTS
- cumulative elapsed timing
- anchors
- measured content correspondence


A nominal 24 fps VFR source may already follow effectively the same programme
timeline as a 24000/1001 reference.


=====================================================================
16. HYBRID REASONING MODEL
=====================================================================

Preferred design:

    CONTENT ANALYSIS
        determines correspondence

    OFFSET ANALYSIS
        determines starting alignment

    FPS/TIMEBASE ANALYSIS
        proposes drift causes

    MULTI-ANCHOR ANALYSIS
        measures actual drift

    EXACT RATIONAL MATCHING
        identifies known relationships

    RESIDUAL ANALYSIS
        validates/rejects them


FPS analysis enhances content analysis.

It does NOT replace it.


=====================================================================
17. TRANSFORM COMPOSITION
=====================================================================

Support:

    F_final =
        F_track ∘ F_source


For affine transforms:

    T1 =
        O_source +
        S_source × T_original


then:

    T_final =
        O_track +
        S_track × T1


Usually:

    S_track = 1


This allows source-wide timing differences and track-specific encoder/subtitle
offsets to remain independently represented.


=====================================================================
18. CLASSIFICATION
=====================================================================

Support classifications including:

- identity
- offset
- linear drift
- offset + linear drift
- recognised rational cadence
- piecewise
- irregular/non-linear
- likely alternate edit/master


=====================================================================
19. CHANGE-POINT DETECTION
=====================================================================

Analyse residual patterns.

Example:

before point:

    scale ≈ 1001/1000


after point:

    same slope
    but +2.4 sec offset


Interpret as likely inserted/deleted content.

Do not distort global scale to hide edit differences.


=====================================================================
20. PIECEWISE MAPPING
=====================================================================

Support:

    F(t) =
        O1 + S1×t
        O2 + S2×t
        ...


Conceptually:

AlignmentSegment
{
    sourceStart
    sourceEnd

    referenceStart
    referenceEnd

    offset

    scaleNumerator
    scaleDenominator

    supportingAnchors[]

    confidence
}


Use for:

- inserted/missing frames
- logos
- black frames
- censorship edits
- alternate credits
- seamless branching
- different masters


=====================================================================
21. FUTURE TIMESTAMP MAP
=====================================================================

Do not make affine/piecewise-affine the hard limit.

Allow architectural support for:

    timestamp-map

where arbitrary:

    source timestamp -> reference timestamp

can represent highly irregular sources.


=====================================================================
22. REUSABLE DOMAIN MODEL
=====================================================================

Strong candidates include:

    Rational
    TimeBase
    Timestamp
    Timeline

    AlignmentAnchor
    AlignmentMapping
    AlignmentSegment
    AlignmentProfile

    AlignmentHypothesis
    AlignmentFit

    OffsetDetector
    DriftDetector
    ChangePointDetector

    ResidualStatistics
    AlignmentConfidence

    TransformComposition
    TimelineMapper


Use existing project conventions and reuse existing suitable types.


=====================================================================
23. ALIGNMENTMAPPING
=====================================================================

Conceptually:

AlignmentMapping
{
    id

    sourceId
    referenceId

    mappingType:
        identity
        offset
        affine
        piecewise
        timestamp-map

    offset

    scaleNumerator
    scaleDenominator

    anchors[]

    segments[]

    residualStatistics

    confidence

    detectedRelationship

    sourceTimeBase
    referenceTimeBase

    analysisMethods[]

    warnings[]

    automaticallyGenerated
    userModified
}


=====================================================================
24. ALIGNMENTANCHOR
=====================================================================

Conceptually:

AlignmentAnchor
{
    sourceTimestamp
    referenceTimestamp

    detectionMethod:
        audio
        video
        subtitle
        chapter
        metadata
        manual
        other

    confidence

    residual

    enabled

    manuallyAdjusted
}


=====================================================================
25. CONFIDENCE / RESIDUALS
=====================================================================

Confidence may consider:

- anchor count
- temporal distribution
- content-match quality
- multimodal agreement
- metadata agreement
- residual size
- exact-rational fit
- outliers
- discontinuities
- VFR complexity


Expose statistics such as:

- maximum absolute residual
- mean absolute residual
- median absolute residual
- RMS residual
- inlier count
- outlier count


=====================================================================
26. PRECISION
=====================================================================

Avoid cumulative floating-point error.

Prefer:

- integer timestamps
- rational timebases
- rational scale factors

Round only when required by final representation.


=====================================================================
27. INVERSE MAPPING
=====================================================================

For:

    T_reference =
        O + S×T_source


provide:

    T_source =
        (T_reference - O) / S


Useful downstream for seeking, previews and source/reference comparison.


=====================================================================
28. PERFORMANCE
=====================================================================

Prefer staged analysis:

Stage 1:
    inexpensive metadata

Stage 2:
    timing hypotheses

Stage 3:
    sparse content anchors

Stage 4:
    denser analysis if uncertain

Stage 5:
    targeted analysis around suspected discontinuities


Do not require full feature-length decode where unnecessary.


=====================================================================
29. SERIALISATION / VERSIONING
=====================================================================

Mappings should be serialisable.

Include as appropriate:

- schema version
- alignment-engine version
- source/reference identity
- anchors
- offset
- exact scale
- segments
- residuals
- confidence


Support reproducibility and future migration/re-analysis.


=====================================================================
30. PUBLIC DOWNSTREAM API
=====================================================================

MeedyaConverter should ultimately be able to:

- supply source/reference timing metadata
- provide or request anchors
- run alignment analysis
- retrieve AlignmentMapping
- retrieve hypotheses
- retrieve confidence/residual statistics
- inspect segments
- apply mapping
- invert mapping
- serialise mappings


Core must not dictate FFmpeg/MKVToolNix command syntax or output codec policy.


=====================================================================
31. CORE INTEGRATION READINESS GATE
=====================================================================

THIS IS A HARD CROSS-PROJECT CHECKPOINT.

Dependent MeedyaConverter implementation must NOT begin until this gate has
passed.

The gate requires:


A. STABLE DOMAIN MODEL
----------------------

At minimum:

- Rational/timebase representation
- Timestamp/timeline representation
- AlignmentAnchor
- AlignmentMapping
- piecewise AlignmentSegment or equivalent
- offset
- rational scale
- confidence/residual representation


B. CORE MATHEMATICS
-------------------

Implemented/tested:

- identity
- offset
- affine
- inverse affine
- exact rational scaling
- transform composition or equivalent


C. ANALYSIS CONTRACT
--------------------

Defined API for:

- timing evidence
- content anchors
- offset
- drift
- FPS/timebase hypotheses
- residuals
- confidence


D. KNOWN-RATE SUPPORT
---------------------

At minimum:

    24 -> 24000/1001
        1001/1000

    24000/1001 -> 24
        1000/1001

through the normal hypothesis/validation model.


E. VFR-SAFE CONTRACT
--------------------

Nominal/min/max VFR frame rates cannot automatically become global scales.


F. PIECEWISE CONTRACT
---------------------

Public API can represent multiple segments.


G. SERIALISATION
----------------

Stable/documented persistence representation exists.


H. TESTS
--------

Relevant tests pass.


I. DOCUMENTATION
----------------

Downstream API and mapping semantics are documented.


J. HANDOFF IDENTIFIER
---------------------

Record an exact Core revision from:

    branch:
        feature/work-in-progress

Prefer the repository's normal release/version workflow if appropriate.

Otherwise record the exact commit SHA.

Do NOT use:

    "latest Core"


=====================================================================
32. CORE-TO-CONVERTER HANDOFF
=====================================================================

When the gate passes, produce an integration/handoff note containing:

Repository:
    https://github.com/MWBMPartners/MeedyaSuite-core

Source working branch:
    feature/work-in-progress

Exact compatible Core:
    <tag/version/commit>


Document:

- public API
- offset-only example
- affine example
- 24 -> 24000/1001 example
- offset + scale example
- piecewise representation
- serialisation/versioning
- known limitations
- downstream requirements


State:

    CORE INTEGRATION READINESS GATE: PASSED

only when actually true.


=====================================================================
33. BRANCH-AWARE HANDOFF REQUIREMENT
=====================================================================

The handoff identifier MUST correspond to code actually present on:

    feature/work-in-progress

or on the project's intended successor/release branch produced through its
normal branch workflow.

Do NOT accidentally record a same-named/older implementation from `main`.

Record:

- branch used
- commit SHA
- version/tag if applicable

so MeedyaConverter can verify the exact implementation it is consuming.


=====================================================================
34. DO NOT START CONVERTER IMPLEMENTATION EARLY
=====================================================================

If both repositories are accessible:

Allowed before gate:

- inspect MeedyaConverter branch `wip/alpha-consolidation`
- identify integration points
- create planning notes/issues if appropriate

Not allowed before gate:

- substantial dependent Converter implementation
- inventing a provisional duplicate AlignmentMapping
- coding against guessed future Core APIs


=====================================================================
35. TEST MATRIX
=====================================================================

At minimum:

1. identity
2. offset only
3. 24 -> 24000/1001
4. reverse mapping
5. rate difference + offset
6. same nominal FPS + actual drift
7. VFR where 1001/1000 is valid
8. VFR where it is invalid
9. generic affine fit
10. 3+ anchor fit
11. bad anchor rejection
12. repeated-content ambiguity
13. one change point
14. multiple segments
15. source transform + track offset
16. long-duration precision
17. rational snap rejected when unsupported
18. rational snap accepted when validated
19. serialization round trip
20. regression tests


=====================================================================
36. IMPLEMENTATION PROCESS
=====================================================================

1. Checkout/update:
       feature/work-in-progress

2. Verify HEAD and repository state.

3. Inspect current code on THAT branch.

4. Inspect existing media/timeline utilities.

5. Inspect Converter branch `wip/alpha-consolidation` read-only if useful.

6. Document existing reusable functionality.

7. Design Core public contract.

8. Implement rational/timeline primitives.

9. Integrate content anchors.

10. Implement offset + affine fitting.

11. Implement residual analysis.

12. Implement rational hypotheses.

13. Implement piecewise/change-point architecture.

14. Implement serialisation.

15. Add tests.

16. Document API.

17. Pass Core Integration Readiness Gate.

18. Record exact branch + commit/tag/version for downstream.


=====================================================================
37. OUT OF SCOPE
=====================================================================

Do NOT implement here:

- MeedyaConverter UI
- FFmpeg converter command planning
- MKVToolNix converter command planning
- actual codec conversion
- audio tempo processing execution
- output-container workflow


Core determines:

    WHAT is the relationship?


Converter determines:

    HOW should that relationship be realised?


=====================================================================
38. FINAL PRINCIPLE
=====================================================================

The shared model is:

    T_reference =
        F(T_source)


Common case:

    T_reference =
        O +
        (S × T_source)


where:

    O
        derives primarily from content-based correspondence/offset analysis

and:

    S
        derives from:

        measured content drift
            +
        timestamps/timebases
            +
        FPS metadata
            +
        exact rational hypotheses


FPS/timebase conversion ENHANCES existing stream analysis.

It does not replace it.

All work for this task must be based on:

    MeedyaSuite-core:
        feature/work-in-progress

NOT the currently lagging default branch `main`.