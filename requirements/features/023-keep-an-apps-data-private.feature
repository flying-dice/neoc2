@app-databases
Feature: Keep an app's data private
  As an app developer
  I want a space in PostgreSQL that no other app can use
  So that I can trust the server with my users' data

  Each app gets a database and a login of its own. Its SQL can be anything, so PostgreSQL itself refuses what is not the app's.

  An app can still find out the names of other apps, because PostgreSQL shows every login the names of all logins and databases.

  How scripts send SQL is still to come, and so is the server that opens the database of an app.

  Rule: What is in an app's space is only for that app

    Background:
      Given the apps `shop` and `blog` have a database
      And `shop` has run:
        """
        CREATE TABLE orders (customer text);
        INSERT INTO orders VALUES ('Ada');
        """

    Scenario: An app uses its own space
      When `shop` runs `SELECT customer FROM orders`
      Then it gets "Ada"

    Scenario: Another app has its own tables, also with the same names
      When `blog` runs `CREATE TABLE orders (customer text)`
      And `blog` runs `SELECT customer FROM orders`
      Then it gets nothing

    Scenario: Another app cannot connect to it
      When `blog` connects to the database of `shop`
      Then PostgreSQL refuses with "permission denied for database"

    Scenario: Another app cannot get more rights
      Then PostgreSQL refuses `blog` these statements:
        | statement                                             | error                                 |
        | SET ROLE neocloud_app_shop                            | permission denied to set role         |
        | SET ROLE postgres                                     | permission denied to set role         |
        | SET SESSION AUTHORIZATION neocloud_app_shop           | permission denied to set session      |
        | ALTER ROLE neocloud_app_shop PASSWORD 'known'         | permission denied                     |
        | GRANT CONNECT ON DATABASE neocloud_app_shop TO PUBLIC | permission denied for database        |
        | DROP DATABASE neocloud_app_shop                       | must be owner of database             |
        | CREATE DATABASE more                                  | permission denied to create database  |
        | CREATE ROLE more                                      | permission denied to create role      |
        | CREATE EXTENSION dblink                               | permission denied to create extension |
        | COPY pg_class TO PROGRAM 'cat'                        | COPY to or from an external program   |
        | SELECT pg_read_file('postgresql.conf')                | permission denied for function        |

    Scenario: Another app cannot take all connections
      When `blog` opens 31 connections at once
      Then PostgreSQL refuses with "too many connections for role"

    Scenario: Another app does not hear its messages
      Given `blog` listens for `news`
      When `shop` runs `NOTIFY news, 'Ada has paid'`
      Then `blog` hears nothing

  Rule: The space stays as it is

    Scenario: After a restart of the server
      Given the app `shop` has a database
      And `shop` has run:
        """
        CREATE TABLE orders (customer text);
        INSERT INTO orders VALUES ('Ada');
        """
      When the server starts again
      And `shop` runs `SELECT customer FROM orders`
      Then it gets "Ada"

    Scenario: An app that is opened several times at once
      When the app `shop` is opened 8 times at once
      Then each of them can connect

    Scenario: What was left half done
      Given only the login of `shop` was made
      When `shop` runs `SELECT 'here'`
      Then it gets "here"

    Scenario: A database that every login may still connect to
      Given the database of `shop` was made, but is open to every login
      When `blog` connects to the database of `shop`
      Then PostgreSQL refuses with "permission denied for database"

  Rule: The administrator needs no more than the right to create logins and databases

    Scenario: An administrator who is no superuser
      Given the administrator can only create logins and databases
      And the apps `shop` and `blog` have a database
      When `blog` connects to the database of `shop`
      Then PostgreSQL refuses with "permission denied for database"
      When `shop` runs `CREATE TABLE orders ()`
      And the server starts again
      And `shop` runs `SELECT count(*)::text FROM orders`
      Then it gets "0"

  Rule: Two apps never share a space because of their names

    Scenario: Names that differ in upper and lower case
      Given the apps `shop` and `Shop` have a database
      When `shop` connects to the database of `Shop`
      Then PostgreSQL refuses with "permission denied for database"

    Scenario: A name that PostgreSQL would cut off, or that needs escapes
      Then an app cannot be opened with these names:
        |                                                     |
        | shop"; DROP DATABASE postgres; --                   |
        | shöp                                                |
        | a23456789012345678901234567890123456789012345678901 |
