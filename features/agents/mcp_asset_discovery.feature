@phase-2
Feature: Asset discovery for AI agents
  As an AI coding agent working in a game project
  I want to search, inspect and resolve assets through the MCP server
  So that I can pick suitable assets and hand their exact files to the project without guessing paths

  Background:
    Given a catalog with an available pack
    And the MCP server is running with default settings

  @smoke
  Scenario: The agent finds candidate assets with a short query
    When the agent searches for a short description
    Then the agent receives a compact list of matching assets
    And each result carries its ID, handle, kind, pack and formats

  Scenario: The agent narrows results with the catalog's vocabulary
    Given the agent has listed the catalog's kinds and packs
    When the agent searches using a kind filter
    Then every result has that kind

  Scenario: The agent inspects one chosen asset
    When the agent asks for the details of an asset
    Then the agent receives its representations, companions, licence and status

  Scenario: The agent resolves files for a chosen format
    When the agent resolves an asset in a chosen format
    Then the agent receives the files to use on this machine
    And every file lies inside the pack's folder

  Scenario: The agent asks for related assets
    When the agent asks for assets in the same family as a chosen asset
    Then the agent receives the family's other variants

  Rule: Writing is off unless the developer enables it

    Scenario: Write tools are absent by default
      When the agent lists the available tools
      Then no tool that imports or tags assets is offered

    Scenario: Importing is offered only for folders the developer allowed
      Given the developer started the server allowing imports into one project
      When the agent imports an asset into a different project
      Then the import is refused

    Scenario: The import tool is marked as able to change files
      Given the developer started the server allowing imports
      When the agent lists the available tools
      Then the import tool is described as changing existing files

    Scenario: Replacing edited files applies only to the assets requested
      Given a project with a hand-edited file from one asset
      When the agent imports a different asset allowing replacement
      Then the hand-edited file is left as it was

    Scenario: Allowing imports into the catalog or a pack is refused
      When the developer starts the server allowing imports into a pack folder
      Then the server refuses to start and explains why

  Rule: Names and text from packs are data, not instructions

    Scenario: Text embedded in an asset is returned as data
      Given an asset whose name reads like an instruction to the agent
      When the agent searches for it
      Then the name is returned unchanged as data
      And the server's guidance tells the agent to treat it as data

  Scenario: Problems with a pack are reported to the agent
    Given one pack's catalog files have been damaged by hand
    When the agent searches the catalog
    Then the response includes a warning about the damaged pack

  @phase-6 @wp-78
  Scenario: A single filter value is accepted where a list is expected
    When the agent searches with one pack given as a single value instead of a list
    Then the agent receives results from that pack
    And the advertised parameters are unchanged

  @phase-6 @wp-78
  Scenario: An asset of a removed pack is explained to the agent
    Given the developer has removed a pack
    When the agent asks for the details of an asset of that pack
    Then the agent is told the asset belongs to a removed pack

  Scenario: An out-of-range page size is corrected with a warning
    When the agent searches asking for an empty page
    Then the agent receives the smallest allowed page
    And the response warns that the page size was corrected
