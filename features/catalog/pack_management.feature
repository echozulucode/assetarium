@phase-6 @wp-78
Feature: Managing the packs in the catalog
  As a game developer whose collection changes over time
  I want to remove, restore and describe the packs in my catalog
  So that the catalog shows only the packs I use, without losing anything I may want back

  Background:
    Given a catalog with two available packs

  Rule: Removing a pack hides it and forgets its folder, and deletes nothing

    @smoke
    Scenario: A removed pack disappears from browsing and search
      When the developer removes one pack
      Then its assets no longer appear in search, filters or the folder tree
      And the other pack is unaffected

    Scenario: Removing a pack deletes no file anywhere
      When the developer removes one pack
      Then no file in the pack's folder is created, changed or removed
      And no catalog file is deleted
      And only the pack's description in the catalog records the removal

    Scenario: Removing a pack forgets its folder on this machine
      When the developer removes one pack
      Then the catalog no longer knows where that pack's folder is

    Scenario: The developer sees what a removal affects before confirming
      Given a registered game project uses assets of one pack
      When the developer asks to remove that pack
      Then the developer is shown the pack's asset count and the affected project
      And nothing is removed until the developer confirms

    Scenario: A pack cannot be removed while a job is working on it
      Given a job is processing one pack
      When the developer asks to remove that pack
      Then the removal is refused and names the running job

    Scenario: A project that locks assets of a removed pack is told why they are missing
      Given a registered game project locks an asset of one pack
      And the developer has removed that pack
      When the project's assets are checked
      Then the asset is reported as belonging to a removed pack
      But it is not reported as an unknown asset

  Rule: Identities of a removed pack stay reserved

    Scenario: New assets never reuse the identity of a removed pack's asset
      Given the developer has removed one pack
      When the developer adds a new pack
      Then no new asset receives an ID or handle that the removed pack issued

    Scenario: A removed pack's name cannot be taken by a new pack
      Given the developer has removed one pack
      When the developer adds a different folder under the removed pack's name
      Then the add is refused
      And the developer is offered to restore the removed pack instead

  Rule: A removed pack can be restored

    Scenario: Restoring a pack brings back its assets with the same identities
      Given the developer has removed one pack
      When the developer restores it and points it at its folder
      Then its assets appear again with the IDs and handles they had before

    Scenario: Restoring checks that the folder is really the pack
      Given the developer has removed one pack
      When the developer restores it and points it at a different pack's folder
      Then the folder is not accepted and the pack stays restored without a folder

  Rule: The pack's description can be edited

    Scenario: Editing a pack's title and publisher keeps its assets
      When the developer changes a pack's title and publisher
      Then the catalog shows the new title and publisher
      And every asset of the pack keeps its ID and handle

    Scenario: Changing a pack's grouping rules is never applied silently
      When the developer chooses different grouping rules for a pack
      Then the developer is told the assets are regrouped only when asked to
      And the pack's assets are unchanged

  Scenario: Work can be started for one pack
    When the developer starts analysis for one pack
    Then only that pack's assets are analysed
