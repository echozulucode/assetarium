@phase-1
Feature: Pack ingest
  As a game developer with a folder of purchased or free asset packs
  I want to add a pack to my catalog once
  So that every asset in it gets a permanent identity I can search, preview and import

  Background:
    Given an empty catalog
    And a pack folder on this machine

  @smoke
  Scenario: Adding a pack records its contents and mints an identity for every asset
    When the developer adds the pack to the catalog
    Then the catalog lists the pack with its release
    And every logical asset in the pack has an asset ID and a readable handle
    And the catalog records the pack's files by their path inside the pack

  Scenario: Several formats of one model become one logical asset
    Given the pack ships one model in several formats with their companion files
    When the developer adds the pack to the catalog
    Then the catalog holds one asset for that model
    And the asset lists each format as a representation
    And each representation lists the companion files it needs

  Scenario: Adding a pack never changes the pack folder
    When the developer adds the pack to the catalog
    Then no file in the pack folder is created, changed or removed

  Scenario: A pack with files that cannot be read is not committed
    Given one file in the pack folder cannot be read
    When the developer adds the pack to the catalog
    Then the add is refused and names the unreadable file
    And the catalog does not list the pack

  Scenario: Adding the same pack twice is refused without risk to its identities
    Given the pack is already in the catalog
    When the developer adds the pack again
    Then the add is refused as already added
    And the developer is pointed to relocating or rescanning the pack
    But the developer is never advised to delete catalog files

  Scenario: An interrupted first add resumes
    Given a first add of the pack stopped after recording the release but before minting identities
    When the developer adds the pack again from the same unchanged folder
    Then the add completes
    And the release recorded earlier is kept as it was

  Scenario: A problem after the identities are committed is a warning, not a failure
    Given the local search index cannot be updated
    When the developer adds the pack to the catalog
    Then the add succeeds with a warning that suggests rescanning
    And the pack's asset identities are committed

  @phase-6 @wp-78
  Scenario: A pack without a version is a valid release
    Given a pack folder with no version, such as a free or self-made pack
    When the developer adds the pack without giving a version
    Then the catalog lists the pack's release as having no version
    And every logical asset in the pack has an asset ID and a readable handle

  @real-data
  Scenario: The KayKit collection groups exactly like the existing knowledge base
    Given the complete KayKit collection and its OKF knowledge base
    When the collection is grouped into logical assets
    Then the model assets and their formats match the knowledge base exactly
    And every model reference resolves to a file in the collection
