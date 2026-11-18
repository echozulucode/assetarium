@phase-1
Feature: Asset details and file resolution
  As a developer or agent that has chosen an asset
  I want its details and the exact files to use on this machine
  So that I can import a model together with everything it needs

  Background:
    Given a catalog with an available pack

  @smoke
  Scenario: Showing an asset lists its formats and licence
    When the developer shows an asset by its ID
    Then the details include its handle, kind, pack and licence
    And the details list every format the asset ships in

  Scenario: Resolving an asset returns the model and its companions
    When the developer resolves an asset in a chosen format
    Then the result lists the model file and every companion file
    And every listed file exists on this machine

  Scenario: Resolution prefers the most portable format when none is chosen
    Given an asset ships in several formats
    When the developer resolves the asset without choosing a format
    Then the result uses the preferred format from the catalog's format order

  Scenario: A missing file is reported rather than hidden
    Given one companion file of an asset was deleted from the pack folder
    When the developer resolves the asset
    Then the result marks that file as missing
    And the other files are still listed

  Scenario: Verifying a resolution detects changed content
    Given one file of an asset was altered after the pack was added
    When the developer resolves the asset with verification
    Then the result reports a content mismatch for that file

  Scenario: An unknown asset is reported as not found
    When the developer shows an asset ID that is not in the catalog
    Then the developer is told nothing was found

  Scenario: Search results never reveal machine paths
    When the developer searches the catalog
    Then the results contain IDs, handles and pack-relative names only
