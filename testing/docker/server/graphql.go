// The GraphQL server: orders, which a mutation adds. A library made it and not we, so what it
// takes and what it says of itself are what a server of somebody else's does.
package main

import (
	"encoding/json"
	"errors"
	"io"
	"log"
	"net/http"
	"strconv"
	"sync"

	"github.com/graphql-go/graphql"
	"github.com/graphql-go/graphql/language/ast"
	"github.com/graphql-go/graphql/language/parser"
)

// mostOrders is how many are kept: this server is up for as long as somebody tests.
const mostOrders = 1000

type order struct {
	ID       string `json:"id"`
	Customer string `json:"customer"`
	Units    int    `json:"units"`
	Status   string `json:"status"`
}

var (
	ordersLock sync.Mutex
	nextOrder  = 3
	orders     = []order{
		{ID: "1", Customer: "Ada", Units: 2, Status: "OPEN"},
		{ID: "2", Customer: "Grace", Units: 1, Status: "SENT"},
	}
)

func orderSchema() graphql.Schema {
	required := func(of graphql.Type) graphql.Type { return graphql.NewNonNull(of) }
	status := graphql.NewEnum(graphql.EnumConfig{
		Name: "Status",
		Values: graphql.EnumValueConfigMap{
			"OPEN": {Value: "OPEN"},
			"SENT": {Value: "SENT"},
		},
	})
	kind := graphql.NewObject(graphql.ObjectConfig{
		Name:        "Order",
		Description: "What a customer asked for.",
		Fields: graphql.Fields{
			"id":       {Type: required(graphql.ID)},
			"customer": {Type: required(graphql.String)},
			"units":    {Type: required(graphql.Int)},
			"status":   {Type: required(status)},
		},
	})
	added := graphql.NewInputObject(graphql.InputObjectConfig{
		Name: "NewOrder",
		Fields: graphql.InputObjectConfigFieldMap{
			"customer": {Type: required(graphql.String)},
			"units":    {Type: graphql.Int, DefaultValue: 1},
		},
	})
	schema, err := graphql.NewSchema(graphql.SchemaConfig{
		Query: graphql.NewObject(graphql.ObjectConfig{
			Name: "Query",
			Fields: graphql.Fields{
				"order": {
					Type:    kind,
					Args:    graphql.FieldConfigArgument{"id": {Type: required(graphql.ID)}},
					Resolve: oneOrder,
				},
				"orders": {
					Type:    required(graphql.NewList(required(kind))),
					Args:    graphql.FieldConfigArgument{"status": {Type: status}},
					Resolve: ordersOf,
				},
			},
		}),
		Mutation: graphql.NewObject(graphql.ObjectConfig{
			Name: "Mutation",
			Fields: graphql.Fields{
				"addOrder": {
					Type:    required(kind),
					Args:    graphql.FieldConfigArgument{"order": {Type: required(added)}},
					Resolve: addOrder,
				},
			},
		}),
	})
	if err != nil {
		log.Fatal(err)
	}
	return schema
}

func oneOrder(p graphql.ResolveParams) (any, error) {
	ordersLock.Lock()
	defer ordersLock.Unlock()
	for _, one := range orders {
		if one.ID == p.Args["id"] {
			return one, nil
		}
	}
	return nil, nil
}

func ordersOf(p graphql.ResolveParams) (any, error) {
	ordersLock.Lock()
	defer ordersLock.Unlock()
	found := []order{}
	for _, one := range orders {
		if status, ok := p.Args["status"]; !ok || one.Status == status {
			found = append(found, one)
		}
	}
	return found, nil
}

func addOrder(p graphql.ResolveParams) (any, error) {
	asked, _ := p.Args["order"].(map[string]any)
	customer, _ := asked["customer"].(string)
	units, _ := asked["units"].(int)
	if units < 1 {
		return nil, errors.New("an order has at least one unit")
	}
	ordersLock.Lock()
	defer ordersLock.Unlock()
	one := order{ID: strconv.Itoa(nextOrder), Customer: customer, Units: units, Status: "OPEN"}
	nextOrder++
	orders = append(orders, one)
	if len(orders) > mostOrders {
		orders = orders[len(orders)-mostOrders:]
	}
	return one, nil
}

// asked is what a client sends, as a JSON or in the address.
type asked struct {
	Query         string         `json:"query"`
	Variables     map[string]any `json:"variables"`
	OperationName string         `json:"operationName"`
}

func askedIn(r *http.Request) (asked, error) {
	var what asked
	if r.Method == http.MethodPost {
		if kind := r.Header.Get("Content-Type"); kind != "application/json" {
			return what, errors.New("send application/json, and not " + strconv.Quote(kind))
		}
		err := json.NewDecoder(io.LimitReader(r.Body, 1<<20)).Decode(&what)
		return what, err
	}
	query := r.URL.Query()
	what.Query, what.OperationName = query.Get("query"), query.Get("operationName")
	if variables := query.Get("variables"); variables != "" {
		err := json.Unmarshal([]byte(variables), &what.Variables)
		return what, err
	}
	return what, nil
}

// hasMutation says whether a document has one: by GET, a server runs none.
func hasMutation(document string) bool {
	read, err := parser.Parse(parser.ParseParams{Source: document})
	if err != nil {
		return false
	}
	for _, one := range read.Definitions {
		if operation, ok := one.(*ast.OperationDefinition); ok && operation.Operation == ast.OperationTypeMutation {
			return true
		}
	}
	return false
}

func graphQL() http.HandlerFunc {
	schema := orderSchema()
	return func(w http.ResponseWriter, r *http.Request) {
		if r.Method != http.MethodGet && r.Method != http.MethodPost {
			http.Error(w, "use GET or POST", http.StatusMethodNotAllowed)
			return
		}
		what, err := askedIn(r)
		if err != nil {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		if r.Method == http.MethodGet && hasMutation(what.Query) {
			http.Error(w, "a mutation goes by POST", http.StatusMethodNotAllowed)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		json.NewEncoder(w).Encode(graphql.Do(graphql.Params{
			Schema:         schema,
			RequestString:  what.Query,
			VariableValues: what.Variables,
			OperationName:  what.OperationName,
			Context:        r.Context(),
		}))
	}
}
