@phase-2 @wip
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
