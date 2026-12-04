## Default Permission

Lets a page of the app open a NoCentralDB database and call it, and delete a closed one: every database of the app, with every space its member belongs to (RFC 0020, "The security boundary"; NOC-531). Grant it only to the windows that need it. The plugin refuses a page that is not of the app's own origin, whatever a capability grants.

#### This default permission set includes the following:

- `allow-open`
- `allow-call`
- `allow-delete-database`

## Permission Table

<table>
<tr>
<th>Identifier</th>
<th>Description</th>
</tr>


<tr>
<td>

`nocentraldb:allow-call`

</td>
<td>

Enables the call command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`nocentraldb:deny-call`

</td>
<td>

Denies the call command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`nocentraldb:allow-delete-database`

</td>
<td>

Enables the delete_database command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`nocentraldb:deny-delete-database`

</td>
<td>

Denies the delete_database command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`nocentraldb:allow-open`

</td>
<td>

Enables the open command without any pre-configured scope.

</td>
</tr>

<tr>
<td>

`nocentraldb:deny-open`

</td>
<td>

Denies the open command without any pre-configured scope.

</td>
</tr>
</table>
