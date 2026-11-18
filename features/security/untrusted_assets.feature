@phase-1 @security
Feature: Untrusted assets
  As a developer who downloads asset packs from many publishers
  I want Assetarium to treat every file and name in a pack as untrusted data
  So that a malformed or hostile pack cannot crash the tools, escape the pack folder or reach my repositories

  Rule: Model files are parsed within bounds

    Scenario: An oversized model description is rejected before parsing
      Given a pack with a model description larger than the allowed size
      When the developer adds the pack
      Then that model's references are rejected as too large
      And the rest of the pack is added

    Scenario: Deeply nested model data is rejected before parsing
      Given a pack with a model whose data is nested beyond the allowed depth
      When the developer adds the pack
      Then that model's references are rejected as too deep
      And the tools keep running

    Scenario: A large binary model is read only as far as its description
      Given a pack with a very large binary model
      When the developer adds the pack
      Then the model's references and animation facts are recorded

  Rule: References and paths never leave the pack

    Scenario Outline: A model reference outside the pack is never followed
      Given a pack with a model that references <target>
      When the developer adds the pack
      Then the reference is recorded as unresolved
      And no file outside the pack is read

      Examples:
        | target                                  |
        | a file above the pack folder            |
        | an absolute path on this machine        |
        | a network share                         |
        | a web address                           |

    Scenario: A link inside a pack folder that points outside it is not followed
      Given a pack folder containing a link to a folder outside the pack
      When the developer adds the pack
      Then the linked content is skipped and reported

    Scenario: Names that cannot be stored safely are skipped and reported
      Given a pack with a file whose name the catalog cannot represent safely
      When the developer adds the pack
      Then that file is listed as unindexable
      And the rest of the pack is added

    @windows @wip
    Scenario: A junction inside a pack folder that points outside it is not followed
      Given a pack folder containing a junction to another drive
      When the developer adds the pack
      Then the junction is skipped and reported

  Rule: Nothing machine-specific reaches a shared file

    Scenario: Committed catalog files hold no absolute paths
      When the developer adds a pack
      Then no committed catalog file contains a path on this machine

    Scenario: The catalog cannot be placed inside a pack folder
      When the developer adds a pack using a catalog folder inside that pack
      Then the add is refused
      And nothing is written to the pack folder
