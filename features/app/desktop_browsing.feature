@phase-6
Feature: Browsing the collection in the desktop app
  As a game developer
  I want a fast visual browser over all my packs
  So that I can find, inspect and hand off assets without digging through folders

  Background:
    Given the app is open on a classified catalog

  @smoke
  Scenario: The gallery shows thumbnails with facet counts
    Then the gallery shows asset thumbnails
    And the filters show counts per pack, kind and category

  Scenario: Search narrows the gallery as the developer types
    When the developer searches for a word
    Then only matching assets remain
    And the facet counts follow the result

  Scenario: An invalid pattern keeps the previous results
    When the developer types an unfinished pattern
    Then the search box explains the problem
    And the previous results stay visible

  Scenario: A model can be rotated and animated
    When the developer opens a character
    Then the character can be rotated by dragging
    And an animation clip from a compatible rig can be played on it

  Scenario: A sprite sheet can be sliced
    When the developer opens a sprite sheet
    Then the detected grid is overlaid
    And selecting a cell shows its column and row

  Scenario: A sound can be played
    When the developer opens a sound
    Then its waveform is shown and it plays

  Scenario: Tags can be edited from the detail panel
    When the developer adds a tag to an asset
    Then the tag is saved to the catalog and shown as the developer's own

  Scenario: Assets go into a registered game project
    Given a registered game project
    When the developer imports selected assets into it
    Then the files are copied and the project's lock is updated
    And the project still passes its check

  @windows
  Scenario: Assets can be dragged out to other programs
    When the developer drags an asset onto a folder or a game engine
    Then the asset's files are copied there

  Scenario: Huge catalogs scroll smoothly
    Given a catalog with a very large number of assets
    When the developer scrolls quickly
    Then scrolling stays smooth

  @security
  Scenario: The app never serves files outside the packs
    When a page asks the app for a path that leaves a pack
    Then the request is refused
