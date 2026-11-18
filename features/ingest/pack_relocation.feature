@phase-1
Feature: Pack relocation
  As a developer who moves asset folders between drives and machines
  I want to point the catalog at a pack's new location
  So that nothing about my assets or projects depends on where the files happen to live

  Background:
    Given a catalog with a pack whose identities are committed

  @smoke
  Scenario: Resolving files after the pack folder moved
    Given the pack folder has been moved to a new location
    When the developer points the catalog at the new location
    Then the location is accepted after a sample of files is verified
    And resolving an asset returns its files under the new location

  Scenario: A folder holding different content is refused
    When the developer points the catalog at a folder with different files
    Then the location is refused
    And the previous location is kept

  Scenario: Relocating never touches committed catalog files
    When the developer points the catalog at the new location
    Then the committed catalog files are unchanged
    And only this machine's location settings record the new folder

  Scenario: A folder inside the catalog is refused as a pack location
    When the developer points the catalog at a folder inside the catalog itself
    Then the location is refused

  @windows @wip
  Scenario: Moving a pack to another drive letter
    Given the pack folder has been moved to another drive
    When the developer points the catalog at the new drive
    Then resolving an asset returns its files on the new drive
