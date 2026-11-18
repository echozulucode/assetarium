@phase-1
Feature: Catalog health
  As a developer who keeps a catalog for years
  I want to be told when the catalog, the local index or a pack folder has drifted
  So that problems are found by a check, not by a broken import

  Background:
    Given a catalog with an available pack

  @smoke
  Scenario: A healthy catalog reports no problems
    When the developer runs the health check
    Then the health check reports no problems

  Scenario: Files removed from or added to a pack folder are reported as drift
    Given a file was removed from the pack folder
    And an unexpected file was added to it
    When the developer runs the health check
    Then the health check reports drift for that pack
    And it suggests rescanning the pack

  Scenario: A pack without a location on this machine is reported
    Given the pack's folder is not available on this machine
    When the developer runs the health check
    Then the health check reports that the pack has no available location

  Scenario: The local index is rebuilt from the catalog alone
    Given the local search index and its cache have been deleted
    When the developer rescans the catalog
    Then searching and showing assets give the same results as before

  Scenario: A damaged pack does not hide the other packs
    Given one pack's catalog files have been damaged by hand
    When the developer searches the catalog
    Then results from the other packs are returned
    And the developer is warned about the damaged pack
