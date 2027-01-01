@console @browser @postgresql
Feature: Run an app from the console in the server
  As an operator
  I want to deploy, inspect, change and remove an app on the page that `neocloud serve` has at `/console/`
  So that I need neither a command line nor a connection to the internet

  `node scripts/lifecycle.mjs` runs these scenarios in this order, in Chromium, against a real server with a PostgreSQL of its own.
  Each `Scenario` here has a function with the same title there, and the run fails if one of the two is missing. They are one story: each goes on
  where the one before has stopped, with one app whose name is new for each run. After that is removed, a second one is for what others do meanwhile.

  What the page shows after a change is compared with what the API and the app answer without the browser. Two things come from the test and not from the server:
  answers that are late or lost, and answers that are failures. A change that succeeds has always been made by the server.

  All the time, the browser reaches only this server, and nothing may be in its console. The token may only be in the header of requests to `/api/`.
  Each change of an app that is there has to name the revision that the page has shown, and none may go to an operation that takes whatever has the name.

  Scenario: The page comes from the program and needs no other server
    Given a server without apps
    When I open `/console/` with an empty cache
    Then the page is the one in `crates/neocloud/console.tar.gz`, with its script and its style
    And its policy lets it connect only to its own server
    And it asks for the token before it asks the server for anything

  Scenario: A wrong token is refused
    When I connect with a wrong token
    Then the page says that the server did not accept it
    And I am still asked for the token

  Scenario: I connect, and see a server without apps
    When I connect with the token, and the server takes its time
    Then the page says that it connects, and then that it loads the projects
    And then there are no projects, and the server is healthy

  Scenario: A list that cannot be read is no empty list
    When the list of apps answers 502 with a page that is no JSON
    Then the page says that the server cannot be reached, and does not say that there are no projects
    When the server answers again and I try again
    Then there are no projects

  Scenario: The token is forgotten when I disconnect or reload
    When I disconnect
    Then I am asked for the token, and the field is empty
    When I connect and reload the page
    Then I am asked for the token again

  Scenario: I create an app from the example
    When I enter a name that no app can have
    Then the page says what is wrong, and I cannot deploy
    When I deploy the example as it is under a new name
    Then the page says that it deploys until the server has answered
    And version 1 runs, and answers what the example says
    When somebody else has sent another app with that name while it was still free, and the server gets it after mine
    Then the server refuses it, and my app stays as it is

  Scenario: The name of an app that is there is not taken twice
    When I create another app with the same name
    Then the page refuses it, and sends no deployment

  Scenario: I see what is in a version
    When I open the code of the app, and the server takes its time
    Then the page says that it loads
    And it lists `main.luau` and `neocloud.json` with their sizes
    When the server answers 500
    Then the page shows the failure

  Scenario: I read the source of a version
    When I view the code, and the server answers 500
    Then the page shows the failure, and no source
    When I view the code again
    Then I see all of `main.luau` as I have deployed it

  Scenario: A server that gives no source still lists the files
    When the server does not have `GET /api/apps/{app}/deployments/{version}/code`
    Then the page lists the files, and says that there is no source to show
    And it offers no viewer, and does not ask for the source

  Scenario: I send a test request to the live version
    When I send a test request
    Then I see the status and the body that the app answers

  Scenario: I deploy version 2
    When I edit the source and deploy it
    Then version 2 runs and answers the new text
    And the page has named the revision that it replaces, which the list of apps has only for who asks for it
    And the code of each version is its own
    And version 1 still answers a test request with its own text, apart from the live version

  Scenario: A version that does not start changes nothing, and the page says why
    When I deploy a script with an error on line 2
    Then the page shows the refusal, and version 2 stays live
    And the overview and the logs name `main.luau:2`

  Scenario: An update that asks for more waits for my grant
    When I upload an archive that also requests `@neocloud/env`
    Then the page shows what it requests before I deploy it
    When I deploy it
    Then it is refused, and version 2 stays live
    When I grant `@neocloud/env` and deploy it again
    Then it is live

  Scenario: A secret that the server refuses has left the page
    When I add a plain setting and a secret, and the server refuses the change
    Then the page still has the setting, and no longer the value of the secret
    And I cannot save before I have entered the secret again or dropped it

  Scenario: I set a setting and a secret
    When I add a plain setting and a secret, and confirm the change
    Then the app has both
    And the page has their names, and no longer the value of the secret
    And a test request shows only the status

  Scenario: Withdrawing what an app needs stops it until I grant it again
    When I withdraw `@neocloud/http`
    Then the page warns me before, and says afterwards that the app has stopped
    When I grant it again
    Then the app runs

  Scenario: An access change that a proxy answers with 503 is not called refused
    When I replace a setting, and the server does it but a proxy answers 503
    Then the page says that it is unknown whether the change was made, and not that nothing has changed
    And I can change nothing, and the change was sent once
    When I load the access again
    Then I can change it again

  Scenario: A deployment whose answer is lost is not sent again
    When I deploy a new version, and the server makes it but its answer does not arrive
    Then the page says that it is not confirmed, and I cannot deploy again
    When the page cannot read what the server has now
    Then it says so, and there is nothing that I could confirm
    When I check again
    Then the page reads the history and only then the list of apps, and shows the new version as the live one
    And I still cannot deploy, also after I have left the page and come back, until I confirm that I have reviewed what the server has
    And the deployment was sent once, and its version is live

  Scenario: A release waits for me
    Given an app without a source
    When I save a source
    And a sync brings an archive that is no app
    Then the page names the problem, and no release waits
    When a sync brings a release
    Then it waits, with its tag, its SHA-256 and what it requests
    And a preview shows what it answers, while the live version goes on

  Scenario: An older server is not asked for more than it can do safely
    When the server has neither `POST /api/apps/{app}/create` nor `POST /api/apps/{app}/invoke-isolated`
    Then I can create no app, and test only the live version
    And I can still deploy a new version of an app, because the server has `POST /api/apps/{app}/replace`

  Scenario: A server that cannot replace safely is sent no new version
    When the server has `POST /api/apps/{app}/deployments` but not `POST /api/apps/{app}/replace`
    Then I can deploy no new version, also if I open the address of the form
    And I can still create an app
    When the server has both, but tells no revisions
    Then I can deploy no new version either
    And I can remove, roll back, change, sync, promote and test nothing, and the page says why
    And nothing but reads is sent

  Scenario: A server that cannot check what I have seen is sent no change
    When the server has the older operations to change an app, but none below `/api/apps/{app}/guarded`
    Then there is nothing to roll back, change, sync, promote or remove, and I can send no test request to the live version
    And I can still preview the release, and test a version that is not live
    And nothing but reads is sent

  Scenario: What the server cannot do is not offered
    When the server says that it can only read
    Then there is nothing to create, deploy, roll back, change, sync, promote or remove
    And a page for an operation that is missing says so, also if I open its address
    And nothing but reads is sent

  Scenario: I promote the release
    When I promote the release
    Then I have to accept its access first
    And it is live and answers, and no release waits

  Scenario: I roll back
    When a rollback answers 500
    Then the page says that it was not confirmed, and the live version stays
    When I roll back to version 1, and the server takes its time
    Then the page says so until the server has answered
    And version 1 is live and answers, and updates from releases are paused

  Scenario: A version that goes live before its test gets no test
    When I send a test request to a version that is not live, and somebody rolls back to it before the server gets the request
    Then the server refuses the test, and the page says that the version is live
    And the page does not send the test to the live version instead

  Scenario: The pages fit on a phone
    When the window is 390 pixels wide
    Then each page of the app can be opened, and none is wider than the window

  Scenario: I remove the app
    When the removal answers 500
    Then the page says that it was not confirmed, and the app is still there
    When I remove it again
    Then it is gone from the page and from the server

  Scenario: I create an app that names its modules in long brackets
    When I enter a script that requires modules as in `require([==[@neocloud/http]==])`, and names another one only in comments and texts
    Then the page shows the modules that the script requires, and not the other one
    When I deploy it
    Then the app has been granted just these, and answers a test request

  Scenario: A new version never brings back an app that was removed
    When I deploy a new version, and somebody removes the app before the server gets it
    Then the server refuses it, and the page says so
    And the app stays removed, and the page sends nothing else

  Scenario: A new version never replaces another app that has got the name
    Given I have entered a new version
    When somebody removes the app and creates another one with the same name and version, and the page sees that one
    Then the page keeps what I have entered, and I cannot deploy it
    When I ask for what is live now and deploy, and the same happens again before the server gets it
    Then the server refuses it, and the other app stays as it is
    When I ask for what is live now and deploy
    Then the new version is live

  Scenario: A removal never removes another app that has got the name
    Given the page asks me whether to remove the app
    When somebody removes it and creates another one with the same name and version, and the page sees that one
    Then I cannot confirm before I have asked for what is live now
    When I confirm, and the same happens again before the server gets it
    Then the server refuses it, and the other app stays as it is
    When I ask for what is live now and confirm again
    Then that app is removed

  Scenario: An access change never reaches what I have not reviewed
    When I save a setting and a secret, and the app is removed and created again before the server gets them
    Then the server refuses them, and the other app has neither
    And the page has dropped both
    When I save a setting, and somebody else sets it before the server gets mine
    Then the server refuses mine, and the app has the other value
    When I review the access again and save my setting
    Then the app has it

  Scenario: A release source never goes to another app, and never takes a free name
    When I save a source, and the app is removed and created again before the server gets it
    Then the server refuses it, and the other app has no source
    And I have to load what is there now, and to enter the source again
    When I save it, and the app is removed before the server gets it
    Then the server refuses it, and the name is free for a new app
    When I save a source for that app
    Then it has the source

  Scenario: A promotion, a rollback and a test request are only for what I have seen
    When I promote a release, and somebody changes the access of the app before the server gets it
    Then the server refuses it, and the release still waits
    When I sync, and somebody changes the source before the server gets it
    Then the server refuses it, and fetches nothing
    When I roll back, and the app is removed and created again with as many versions before the server gets it
    Then the server refuses it, and the other app keeps its live version
    When I send a test request, and the same happens
    Then the server refuses it, and the page sends no other before I have asked for what is live now

  Scenario: The code of an app is not shown for another one that has got the name
    Given I have viewed the source of an app
    When somebody removes the app and creates another one with the same name and version, and the page sees that one
    Then the page drops the source and the files, and reads the versions and the files again
    And it reads the source of the other app only when I view the code again

  Scenario: The history is read again only when something has changed
    Given the page shows the deployments of an app
    When the page gets the list of apps again and nothing has changed
    Then it does not read the history again
    When somebody changes the access of the app
    Then the page reads the history once
    When I refresh the history
    Then the page reads it again

  Scenario: The server refuses each guarded change of what has changed since
    Given an app whose access has changed since a client has read its revision
    When the client sends each of the changes below `/api/apps/{app}/guarded` with that revision
    Then each answers 409 with the code `stale_revision`, or 400 without a proper revision, and nothing has changed
    And the access and the source have the revision of the list, but only for who asks for it
    When the client sends them with the revision that is live
    Then each but the sync, which would fetch from GitHub, succeeds
    And each change makes another revision, also one by an older client, and a test request makes none

  Scenario: A token that is no longer valid ends the session
    When the server answers 401 to who was connected
    Then I am asked for the token, and the page says why
