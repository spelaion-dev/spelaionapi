# The security of the MCP server

What could go wrong when an agent uses `spelaionapi mcp`, what stops it, and the test that proves
it. How it is used, and each limit in detail, is in [the MCP server](mcp.md). How to report a way
around any of this is in [`SECURITY.md`](../SECURITY.md).

A line that says what the program does names its test. What has no test is
[at the end](#what-no-test-proves), and is not promised.

## What is protected
- **The person's secrets:** passwords, tokens and keys, wherever they are kept.
- **Their servers:** nothing is changed in one, and none is reached that they did not choose.
- **What they have:** which requests, environments and folders there are, and where.
- **The account of what was done:** the audit.

## Who could do harm
| Who | What they can do |
|---|---|
| **The agent** | Call the two tools with anything in them, as often as it wants. It may be wrong, or have been led by a text that it read. It is never trusted |
| **A server that answers** | Write anything in its answer: instructions for the agent, what it was sent, an address to go to, an answer with no end |
| **Who writes in a team's repository** | Change any of its files, or put links in it, which arrive with a pull |
| **Another program of the same person** | Everything that the person can. [Nothing here stops it](#what-this-does-not-stop) |

Every decision is taken in the core (`crates/spelaionapi-core/src/agents/` and
`environments/agent_guard.rs`). The server itself only reads what it is asked and writes what the
core says.

## Where the tests are
| In the tables | File |
|---|---|
| **agents** | `crates/spelaionapi-core/tests/agents.rs` |
| **route** | `crates/spelaionapi-core/tests/route.rs` |
| **folders** | `crates/spelaionapi-core/tests/folders.rs` |
| **check** | `crates/spelaionapi-core/tests/check.rs` |
| **audit** | `crates/spelaionapi-core/src/agents/audit.rs` |
| **sending** | `crates/spelaionapi-core/src/agents/sending.rs` |
| **identity** | `crates/spelaionapi-core/src/environments/tests/client_identity.rs` |
| **clients** | `crates/spelaionapi-core/src/mcp_clients/tests.rs` |
| **client** | `crates/spelaionapi-mcp/tests/client.rs` |
| **session** | `crates/spelaionapi-mcp/src/session.rs` |
| **program** | `apps/cli/tests/mcp.rs` |

## The agent wants more than it was given
| What stops it | Test |
|---|---|
| With nothing said, it can use nothing | agents: `with_nothing_said_there_is_nothing` |
| Another environment or collection is refused, also by a path that goes up or in other capitals, and with the words of one that is not there | agents: `another_environment_or_collection_is_as_one_that_is_not_there` |
| What the person takes back counts at the next call. A file that does not load gives nothing | agents: `a_file_that_does_not_load_gives_nothing_and_a_change_counts_at_once` |
| What is taken back while a request is prepared is not sent, and one on its way is cut | agents: `what_is_taken_back_while_it_is_prepared_is_not_sent`, `a_send_stops_when_it_is_cancelled_or_not_allowed_any_more` |
| A new environment does not take the name of one that agents have, nor is one made while what they have cannot be read | folders: `a_new_environment_is_not_called_as_one_that_agents_have`, `a_name_that_agents_have_is_the_same_in_any_case_of_its_letters`, `a_name_that_agents_have_counts_whatever_folders_are_open`, `no_environment_is_made_while_what_agents_have_does_not_load` |
| There are two tools. Another one, or an argument that they do not have such as another address, is refused | client: `a_client_sees_two_tools_and_each_call_is_in_the_audit` |

## The agent wants to change something in a server
| What stops it | Test |
|---|---|
| Only `GET`, `HEAD` and `OPTIONS` are sent. It is looked at before any secret is read | agents: `nothing_that_writes_is_sent_nor_reads_a_secret` |
| Nor is one that reads and asks for another method in a header, in a field of a form or after a redirect | agents: `nothing_that_writes_is_sent_nor_reads_a_secret`, `another_method_is_looked_for_in_a_body_and_after_a_redirect` |
| A GraphQL mutation is not sent, nor what may be one | agents: `a_graphql_mutation_is_not_sent_by_any_method` |
| What would be a question for the person is a no: an environment that asks before each send, a secret that is typed, the password of a certificate | agents: `what_would_be_asked_is_refused`; identity: `an_agent_is_told_that_a_password_is_missing_and_never_asked_for_it` |
| So is an SSH server that nobody has accepted, and a password of the way there | route: `what_the_way_would_ask_stops_what_an_agent_sends` |

## The agent, or an answer, wants to take it to another server
| What stops it | Test |
|---|---|
| A request goes only to the `hosts` of its environment, also with no secret, and its `Host` header says one of them. With no `hosts` it goes nowhere | agents: `it_goes_only_to_the_hosts_of_its_environment_also_with_no_secret` |
| A redirect is followed only to them | agents: `a_redirect_is_followed_only_to_the_hosts_of_the_environment` |
| It goes by the person's proxy. If which one is not known, it is not sent | agents: `it_goes_by_the_proxy_of_the_person_or_not_at_all` |
| On Linux, what the server takes of the person's session never says what to load or to run, and only the person's own bus is asked | session: `nothing_that_says_what_to_load_or_to_run_is_taken`, `an_address_of_the_bus_that_may_start_a_program_is_not_taken`, `only_a_bus_that_nobody_else_can_have_put_is_asked` |

## The agent wants a secret
| What stops it | Test |
|---|---|
| A secret that was sent is `***` in the answer, also when the server repeats it, and it is in no file | agents: `what_the_person_lets_is_listed_and_sent_with_no_secret_told` |
| What a person is not shown in the app is not told either: what is a secret by where it is used | agents: `what_a_person_is_not_shown_is_not_told_to_an_agent` |
| A signature, and what makes it, is not told | agents: `an_agent_is_not_told_what_signs_a_request` |
| What may be a key in the path of an address is `***`, in the list, in the answer and in where it points | agents: `a_key_in_the_path_of_an_address_is_not_told`, `a_key_in_the_path_is_not_told_by_what_comes_back`, `a_key_that_an_answer_brings_is_not_told_by_the_next_one`, `a_short_key_with_the_kind_of_a_file_and_a_phrase_are_not_told` |
| A body where a secret could not be found is not told: one that is not text, one still encoded, or one with a secret too short to look for | agents: `what_is_told_of_an_answer_is_bounded_and_hides_what_it_cannot_look_into`, `a_body_that_is_still_encoded_is_not_told_and_it_says_so` |
| Who sends an address, as in `https://ana:password@…`, is not told | agents: `who_sends_an_address_in_a_log_is_not_told` |
| A refusal does not say what is in the place of another method: it may be a secret | agents: `a_secret_where_another_method_would_be_is_not_told` |
| An answer's cookie is not sent in the next call | agents: `a_cookie_does_not_go_from_one_call_to_another` |

## The agent wants to know about the person
| What stops it | Test |
|---|---|
| Where their files are is not told | agents: `where_the_files_of_the_person_are_is_not_told`, `where_the_certificates_of_an_environment_are_is_not_told` |
| Nor which proxy they go by | agents: `the_proxy_of_the_person_is_in_the_audit_and_is_not_told` |

## A team's repository wants to use the agent
| What stops it | Test |
|---|---|
| A team's request is sent only while the folder is as the person trusted it | agents: `a_teams_collection_is_sent_only_while_it_is_as_the_person_trusted_it` |
| No file of a repository lets agents use anything, and `spelaionapi check` refuses one that tries | agents: `a_teams_collection_is_sent_only_while_it_is_as_the_person_trusted_it`; check: `the_access_of_agents_and_the_trust_are_each_persons` |
| When a folder that was trusted becomes a link, its requests are not sent, though what is behind it is the same | agents: `a_link_that_a_pull_brings_takes_nothing_to_an_agent` |
| What is let in one folder does not serve for another one that a link leads to | agents: `what_is_let_in_a_folder_is_never_of_another_one` |

## Something is done and nobody knows
| What stops it | Test |
|---|---|
| A call is in the audit before anything is sent, and its end before it is told. If it cannot be written, nothing is sent, or nothing is told | agents: `with_no_audit_nothing_is_sent_and_nothing_is_told`; program: `with_no_place_for_its_audit_it_does_not_start` |
| A call that was cut, cancelled on its way or refused is there too | agents: `a_call_that_is_cut_is_in_the_audit`, `a_call_that_asks_for_nothing_there_is_is_in_the_audit_too`; client: `a_call_that_the_client_cancels_is_stopped_and_its_end_is_in_the_audit` |
| This program never changes nor deletes what is there | audit: `what_is_written_stays_as_it_is` |
| What was sent is never said to be refused | audit: `what_was_sent_is_never_said_to_be_refused`; sending: `a_send_that_cannot_be_told_is_not_said_to_be_refused` |
| What an agent writes cannot pass for something else there: letters that are not seen are taken out | audit: `what_is_not_seen_is_not_kept_of_what_an_agent_says` |

## The agent or a server wants to use everything up
| What stops it | Test |
|---|---|
| Calls have a pace. The ones that are too many wait, before they are in the audit | agents: `too_many_calls_wait_for_their_turn_before_they_are_in_the_audit`, `a_call_that_is_cancelled_while_it_waits_leaves_its_turn` |
| A send that never ends is stopped, and so is an answer that is too big, also once it is decompressed | agents: `what_never_ends_and_what_is_too_big_are_stopped`, `an_answer_that_grows_once_it_is_decoded_is_stopped` |
| A long list comes in parts, and what is told of an answer has a limit | agents: `a_long_list_comes_in_parts_and_a_folder_has_only_its_own`, `what_is_told_of_an_answer_is_bounded_and_hides_what_it_cannot_look_into` |

## The files of the programs that run agents
The app writes its entry in them when the person asks, and they may hold the keys of others.

| What stops harm | Test |
|---|---|
| All the rest of the file stays as it is | clients: `all_the_rest_of_a_json_stays_as_it_is_written`, `all_the_rest_of_a_toml_stays_as_it_is_written`, `what_the_person_added_to_our_entry_stays` |
| One that is not as it has to be is left alone, and what it has is not said | clients: `a_file_that_is_not_as_it_has_to_be_is_left_alone_and_not_quoted` |
| One that changes meanwhile is not written over | clients: `a_file_that_changes_while_the_new_one_is_written_is_left_as_it_is_now` |

## What this does not stop
- **An agent that can also write the person's files or run programs.** It can give itself access, or
  send with another program. These limits are for one that has only this server.
- **A server that changes something with a `GET`.**
- **Where a name of `hosts` leads.** A name is allowed and not an address, so whoever has it can
  make it lead to the person's own network.
- **What an answer says to the agent.** Each result starts by saying that it is data and not
  instructions (client: `a_client_sees_two_tools_and_each_call_is_in_the_audit`). That helps the
  agent and is no barrier: the barrier is what it cannot do.
- **What the agent does with what it was let see.** Its provider reads it too.
- **Who the agent is.** The audit has the name that it gives, and nothing proves it.
- **A secret that is not known as one,** or that a server gives changed in a way that is not looked
  for.

## What no test proves
- That at most four requests are on their way at once.
- That a cookie which the person keeps in the app is not sent for an agent. Each call is made with
  none, but no test keeps one first.
- That the names of this page are still those of the tests: nothing checks it.

A weakness that is found is told in an advisory once a version has its fix, and not here before
([`SECURITY.md`](../SECURITY.md)).
