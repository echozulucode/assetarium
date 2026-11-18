@phase-1
Feature: Asset search
  As a developer or agent looking for something to put in a game
  I want to search the catalog with short queries and filters
  So that I find the right logical asset quickly, whatever its file names look like

  Background:
    Given a catalog with several packs

  @smoke
  Scenario: A word finds the assets whose names contain it
    When the developer searches for a word
    Then every result's name, path, tags or pack contains that word
    And each result is one logical asset with all its formats

  Scenario: Excluding a word removes its matches
    When the developer searches for a word while excluding another
    Then no result contains the excluded word

  Scenario: Filters narrow results by pack, kind and format
    When the developer searches with a pack filter and a format filter
    Then every result belongs to that pack
    And every result ships in that format

  Scenario: File-level search finds individual files by folder pattern
    When the developer searches files with a folder pattern
    Then every result is a file whose path matches the pattern

  Scenario: Accented names are found however the query is typed
    Given an asset whose name contains an accented letter
    When the developer searches using a differently composed form of that letter
    Then the asset is found

  Rule: Paging through results is stable

    Scenario: Pages join into the full result list without repeats
      Given a search with more results than fit on one page
      When the developer follows the next-page cursor to the end
      Then the pages together contain every result exactly once

    Scenario: A cursor from before a catalog change is refused
      Given a next-page cursor from an earlier search
      And the catalog has changed since
      When the developer uses the cursor
      Then the developer is told to run the search again

    Scenario: A cursor cannot be reused for a different search
      Given a next-page cursor from one search
      When the developer uses it with a different query
      Then the cursor is refused as belonging to another search
