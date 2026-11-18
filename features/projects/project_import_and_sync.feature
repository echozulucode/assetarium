@phase-2 @wip
Feature: Project import and sync
  As a developer building a Godot game in a git repository
  I want to declare the assets my project uses and have them copied in reproducibly
  So that the repository stays small, never holds commercial asset files, and any machine can restore them

  Background:
    Given a catalog with an available pack
    And a Godot project in a git repository

  @smoke
  Scenario: Importing an asset copies it with its companions and records the choice
    When the developer imports an asset into the project
    Then the asset's files and companions are copied into the project
    And the project's asset list names the asset by ID
    And the project's lock records exactly which files and content were copied

  Scenario: Imported files are kept out of version control
    When the developer imports an asset from a pack that forbids committing
    Then the copied files are excluded from the repository
    And the project's asset list and lock are not excluded

  Scenario: Folder names with special characters are still excluded correctly
    Given the pack's folders have names that look like ignore-file patterns
    When the developer imports an asset from that pack
    Then every copied file is excluded from the repository

  Scenario: Sync restores the exact locked files on a fresh clone
    Given a fresh clone of the project with no asset files
    When the developer syncs the project
    Then the locked files are copied in with their locked content

  Scenario: A shared texture is copied once
    When the developer imports two assets that share a texture
    Then the texture is copied into the project once

  Rule: The check works without the catalog or the packs

    Scenario: Checking a consistent project passes in CI
      Given a machine with neither the catalog nor the asset packs
      When CI checks the project
      Then the check passes

    Scenario: A project whose asset list and lock disagree fails the check
      Given an asset was added to the project's asset list without syncing
      When CI checks the project
      Then the check fails and names the unlocked asset

  Rule: Sync never surprises the developer

    Scenario: A selector that now names a different asset is refused
      Given the project selects an asset by handle
      And that handle now leads to a different asset than the locked one
      When the developer updates the project's assets
      Then the update is refused and explains the change

    Scenario: Sync never deletes files it did not write
      Given the developer removed an asset from the project's asset list
      And a file at that asset's destination was edited by hand
      When the developer syncs the project
      Then the edited file is left in place

    Scenario: Sync writes only inside the project's asset folders
      When the developer imports an asset with a destination outside the project
      Then the import is refused

    Scenario: Unchanged files of a removed asset are deleted
      Given the developer removed an asset from the project's asset list
      And that asset's files are unchanged since they were copied
      When the developer syncs the project
      Then the asset's files are removed from the project

    Scenario: An import never deletes files
      Given the developer removed an asset from the project's asset list by hand
      When the developer imports a different asset
      Then the removed asset's files are still on disk

    Scenario: One edited file does not stop the others being restored
      Given a fresh clone where one asset file was edited by hand
      When the developer syncs the project
      Then every other locked file is restored
      And sync reports the edited file and how to replace it

    Scenario: A failed sync takes back only what it wrote
      Given a sync that fails partway through copying
      When the failure is reported
      Then the files that sync created are removed
      And the files that were already there are untouched
      And the report lists what was written and what was taken back

    Scenario: Two writers at once do not corrupt the project
      Given an import is already changing the project
      When a second import starts in the same project
      Then the second import waits its turn or is refused
      And the project's asset list and lock stay consistent

  Rule: Asset files never become visible to git

    Scenario Outline: Files left on disk stay excluded after the asset list changes
      Given an imported asset's files are on disk
      When the developer <change> and syncs the project
      Then every asset file still on disk is excluded from the repository
      And the repository shows no asset file as untracked

      Examples:
        | change                                   |
        | removes the asset from the asset list    |
        | moves the asset to another destination   |
        | renames the vendor folder                |
        | removes the last asset from the project  |

    Scenario: Pack files that would change git or Godot behaviour are not copied
      Given a pack that contains files named like git or Godot control files
      When the developer imports an asset from that pack
      Then those control files are skipped with a reason
      And the asset's other files are copied

    Scenario: Very long destination paths are flagged
      Given an asset whose destination path is longer than Windows handles comfortably
      When the developer imports the asset
      Then the import succeeds with a warning about the long path
