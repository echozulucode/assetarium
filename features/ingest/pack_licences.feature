@phase-6 @wp-78
Feature: Pack licences
  As a game developer who mixes bought and free packs with packs I make myself
  I want each pack's licence found and recorded from the files the pack ships
  So that I know what I may ship in a game without opening every pack folder

  Licences are found in the pack folder and recorded in the catalog. A licence is only
  recorded on its own when the pack's files name it without doubt.

  Rule: A licence the pack's files name without doubt is recorded

    @smoke
    Scenario: Adding a pack with a clear licence file records the licence
      Given a pack folder whose licence file grants a well-known licence
      When the developer adds the pack to the catalog
      Then the pack's licence is recorded as found in that file
      And the licence is marked as detected, so the developer can tell it was not typed

    Scenario Outline: Licence files are found where publishers put them
      Given a pack folder with its licence file <where>
      When the developer adds the pack to the catalog
      Then the pack's licence is recorded as found in that file

      Examples:
        | where                                            |
        | at the top of the folder                         |
        | inside each sub-pack folder                      |
        | in a documentation folder inside a sub-pack      |
        | in a text file saved with a two-byte encoding    |

    Scenario: A collection with many identical licence files is one clear licence
      Given a collection whose every sub-pack ships the same licence file
      When the developer adds the collection to the catalog
      Then one licence is recorded for the collection

    Scenario: Packs already in the catalog get their licence found
      Given packs were added to the catalog without a licence
      And their folders ship clear licence files
      When the developer checks the licences of all packs
      Then each of those packs has its licence recorded as detected
      And the developer sees a summary of what was recorded and what needs a look

  Rule: Nothing doubtful is recorded on its own

    Scenario: Licence files that disagree are shown, not recorded
      Given a pack folder whose licence files grant different licences
      When the developer adds the pack to the catalog
      Then no licence is recorded
      And the developer is shown the files that disagree

    Scenario: A commercial licence is offered for review, not recorded
      Given a pack folder whose licence file is a publisher's own commercial licence
      When the developer adds the pack to the catalog
      Then no licence is recorded on its own
      And the pack is shown with a licence file to review instead of "no licence"

    Scenario: A licence the developer recorded is never replaced by detection
      Given a pack whose licence the developer recorded by hand
      And its folder ships a licence file naming another licence
      When the developer checks the licences of all packs
      Then the developer's licence is kept
      And the difference is reported

    Scenario: Detection can be turned off for one add
      Given a pack folder with a clear licence file
      When the developer adds the pack without licence detection
      Then no licence is recorded

  Rule: The developer's own packs need no licence

    Scenario: A pack the developer made is marked as the developer's own
      Given a pack folder the developer made, without a licence file
      When the developer adds the pack as the developer's own work
      Then the pack is shown as the developer's own
      And it is never flagged as missing a licence

    Scenario: A bought pack with no licence recorded is flagged
      Given a pack that is not the developer's own and has no licence recorded
      When the developer lists the packs
      Then the pack is flagged as having no licence

  Scenario: A recorded licence shows on every asset of the pack
    Given a pack with a recorded licence
    When the developer or an agent looks at one of its assets
    Then the asset's details show the pack's licence
    And the licence filter counts the asset
