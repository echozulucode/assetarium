@phase-5
Feature: Asset classification
  As a game developer with packs from several publishers
  I want assets labelled with a shared vocabulary of kinds, categories and tags
  So that I can filter a mixed collection the same way across publishers

  Background:
    Given a catalog with packs from several publishers

  @smoke
  Scenario: Rules label most assets of a well-named pack
    When the developer classifies the catalog with the rule packs
    Then most assets of the pack have a category
    And the labels use only the shared vocabulary

  Scenario: Classifying twice changes nothing
    Given the catalog has been classified
    When the developer classifies it again
    Then no label changes

  Scenario: Labels decided only by a folder are marked provisional
    Given an asset whose category comes only from its folder name
    When the developer looks at the asset
    Then its category is marked provisional

  Scenario: Measured facts beat guesses
    Given a model that analysis found to be rigged
    When a rule or a model answer says it is not rigged
    Then the asset stays rigged

  Scenario: Hand edits win and are validated
    When the developer sets a category on an asset by hand
    Then the asset shows that category
    And a category outside the shared vocabulary is refused without changing anything

  Scenario: The leftovers become a short review queue
    Given some assets could not be classified by rules
    When the developer asks for the review queue
    Then similar leftovers are grouped into families with contact sheets

  Scenario: An audit records how accurate a run was
    Given a classification run
    When the curator judges a sample of its labels
    Then the run's accuracy is recorded
    And a run cannot be accepted with too few judgements

  Scenario: Kits from the old index are migrated without touching it
    Given the retiring index has curated groups for a pack
    When the developer migrates them
    Then the catalog gains the kits
    And the old index is unchanged

  @security
  Scenario: The paid classifier never runs by accident
    Given the language-model batch has been prepared offline
    When nobody has supplied an API key and a spending cap
    Then nothing is sent and nothing is charged

  @security
  Scenario: Text inside asset names stays data for the model
    Given an asset whose name reads like an instruction
    When a batch request is prepared
    Then the name appears only inside the quoted data section
