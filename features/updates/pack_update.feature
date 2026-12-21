@phase-3
Feature: Pack update
  As a developer who downloads a newer release of a pack
  I want to review what changed before the catalog accepts it
  So that renamed folders cost nothing, real changes are visible, and my projects are protected

  Background:
    Given a catalog with a committed release of a pack
    And a newer release of the pack in a folder on this machine

  @smoke
  Scenario: Staging an update produces a report and changes nothing
    When the developer stages the update
    Then a report lists unchanged, moved, changed, new and removed files per sub-pack
    And the catalog is unchanged

  Scenario: Applying the reviewed report commits exactly what was reviewed
    Given the developer has staged and reviewed the update
    When the developer applies the report
    Then the catalog holds the release and identities shown in the report

  Scenario: A report is refused if anything changed since it was staged
    Given the developer has staged the update
    And the pack's catalog files changed afterwards
    When the developer applies the report
    Then the apply is refused as stale

  Scenario: A sub-pack that would lose many assets needs explicit acceptance
    Given the new release removes a large share of one sub-pack's assets
    When the developer applies the report without accepting those removals
    Then the apply is refused and names the sub-pack

  Scenario: Projects using changed or removed assets are listed in the report
    Given a registered project uses an asset that the new release changes
    When the developer stages the update
    Then the report lists the project and the affected asset

  @phase-6 @wp-78
  Scenario: A versioned release follows a release with no version
    Given the committed release of the pack has no version
    When the developer stages a newer release with a version
    Then the update is accepted in order without asking for a sequence number

  @phase-6 @wp-78
  Scenario: A newer release may also have no version
    When the developer stages the newer release without giving a version
    Then the update is staged as a release with no version
    And it is ordered after the committed release

  @real-data
  Scenario: Replaying the measured KayKit update gives the same result
    Given the previous KayKit release recorded from the knowledge base
    When the current KayKit release is staged against it
    Then the file counts match the measured identity replay exactly
    And no old asset ID is given to two new assets
