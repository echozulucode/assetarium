Feature: Asset identity
  As a developer whose game projects refer to assets by ID or handle
  I want an asset's identity to survive renames, moves and pack updates
  So that my projects keep pointing at the same assets for as long as I use them

  Rule: Identities are minted once and never derived from names or paths

    @phase-1
    Scenario: Asset IDs are unique across the whole catalog
      Given a catalog with several packs
      When a new pack is added
      Then no asset ID in the new pack is used by any other pack

    @phase-1
    Scenario: Asset IDs carry no publisher text
      When a pack is added
      Then no asset ID contains the pack's folder name, version label or file path

  Rule: A handle, once issued, belongs to its asset forever

    @phase-1
    Scenario: A handle that collides gets a distinct suffix
      Given two assets in a pack would earn the same handle
      When the pack is added
      Then each asset receives a different handle

    @phase-3 @wip
    Scenario: A renamed asset keeps its old handle as a redirect
      Given a project selects an asset by its handle
      And a pack update renames that asset
      When the developer looks up the old handle
      Then the lookup reaches the same asset and reports the redirect

    @phase-3 @wip
    Scenario: An old handle is never given to a different asset
      Given an asset's handle has changed in a pack update
      And a new asset in a later release would earn the old handle
      When the later release is applied
      Then the new asset receives a different handle

  Rule: Pack updates carry identities forward by content

    @phase-3 @wip
    Scenario: Files moved to a renamed folder keep their asset IDs
      Given a pack release whose folders were renamed without changing file content
      When the developer applies the release
      Then every asset keeps its asset ID

    @phase-3 @wip
    Scenario: A byte-for-byte copy elsewhere in the pack gets its own identity
      Given a new release copies an existing file into another sub-pack
      When the developer applies the release
      Then the original keeps its asset ID
      And the copy receives a new asset ID
