@phase-7 @wp-78
Feature: Versions, releases and updates of Assetarium itself
  As the developer who maintains Assetarium
  I want one command to set the version and a tag to build a release
  So that installed copies update themselves and no release ships with mismatched versions

  Background:
    Given the Assetarium source at a committed state

  @smoke
  Scenario: Bumping the version changes every place that carries it
    When the maintainer bumps the version to the next patch
    Then the app, the command line and the MCP server all report the new version

  Scenario: Bumping and tagging stops short of publishing
    When the maintainer bumps the version and asks for a tag
    Then the change is committed and tagged on this machine
    But nothing is pushed

  Scenario: A release whose tag disagrees with the version is refused early
    Given a tag whose version differs from the version in the source
    When the release is built from that tag
    Then the release stops before building and names the mismatch

  Scenario: A release is a draft until the maintainer publishes it
    When a release is built from a matching tag
    Then the installer and the update manifest are attached to a draft release
    And installed copies are not offered the update yet

  Scenario: A dry run builds an installer without a release
    When the maintainer starts a release dry run
    Then an installer is produced for testing
    And no release is created

  Scenario: An installed copy offers a published update
    Given an installed copy of an older version
    And a newer release has been published
    When the app checks for updates
    Then the developer is offered the newer version
    And the update installs only if it is signed by the maintainer's key

  Scenario: No network never stops the app
    Given an installed copy without network access
    When the app checks for updates
    Then the app keeps working and shows its version quietly
